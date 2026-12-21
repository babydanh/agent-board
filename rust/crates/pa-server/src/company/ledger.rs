//! The ledger family under `--engine rust` (`server/src/ledger/handler.ts` and
//! `openSpecChanges.ts`) over the `ledger` slice, and the per-socket snapshot
//! subscription of `httpServer.ts` (privileged sockets only, sent past the egress
//! gate as Node's `safeSend` does, never through the public broadcast).
//!
//! Scope: one [`Ledger`] per board process; subscribers per socket (dropped when it
//! closes); the watch count Rust keeps is this board's subscriber count.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::company::services::Services;
use crate::ingress::{FALLBACK_REQUEST_ID, Outbound};

const REASON_BAD_WINDOW: &str = "Khoảng thời gian không hợp lệ.";
const REASON_COMMAND_FAILED: &str = "Không thực hiện được lệnh cây git.";
/// `LEDGER_TIMELINE_WINDOWS` (`ledger/constants.ts:77`).
const TIMELINE_WINDOWS: [f64; 4] = [15.0, 60.0, 360.0, 1440.0];
/// No deadline in Node's handler; an hour bounds a call the slice never answers.
const CALL_WAIT: Duration = Duration::from_hours(1);
/// The `watch` deadline of the stub (`deadlineMs: 10_000`).
const WATCH_WAIT: Duration = Duration::from_secs(10);
const MAX_OPEN_SPEC_FILE_BYTES: u64 = 256 * 1024;
const OPEN_SPEC_FILES: [&str; 3] = ["proposal.md", "tasks.md", "handoff.md"];

/// True for the types `handleLedgerMessage` owns.
#[must_use]
pub fn is_ledger_type(kind: &str) -> bool {
    crate::ingress::LEDGER_TYPES.contains(&kind)
}

/// The ledger family of one board.
pub struct Ledger {
    services: Arc<Services>,
    subscribers: Mutex<HashMap<String, Arc<dyn Outbound>>>,
    watch: WatchSender,
}

/// Reads the listener count now; `None` once its owner is gone.
type CountFn = Arc<dyn Fn() -> Option<usize> + Send + Sync>;
/// Tells the slice one count (`ledger.watch [count]`).
type SendFn = Arc<dyn Fn(usize) -> pa_rpc::BoxFuture<()> + Send + Sync>;

/// The single sender of `ledger.watch`: one task sends one count at a time and reads the
/// count when it sends, so the counts reach the slice in order and the last one is the
/// current one (Node counts in step, `ledgerService.ts:185`). Scope: one per [`Ledger`].
struct WatchSender {
    changed: Arc<tokio::sync::Notify>,
}

impl WatchSender {
    fn start(count: CountFn, send: SendFn) -> Self {
        let changed = Arc::new(tokio::sync::Notify::new());
        let wake = Arc::clone(&changed);
        tokio::spawn(async move {
            loop {
                wake.notified().await;
                let Some(now) = count() else {
                    break;
                };
                send(now).await;
            }
        });
        Self { changed }
    }

    /// The count changed; changes made while a send runs collapse into the next one.
    fn changed(&self) {
        self.changed.notify_one();
    }
}

impl Drop for WatchSender {
    fn drop(&mut self) {
        // Wakes the task so it finds its owner gone and ends.
        self.changed.notify_one();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn command_result(request_id: &str, ok: bool, reason: &str) -> Value {
    json!({ "type": "ledgerCommandResult", "requestId": request_id, "ok": ok, "reason": reason })
}

fn text(msg: &Map<String, Value>, key: &str) -> String {
    msg.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

/// Copies the members `outcome` has (Node's `reason: outcome.reason` drops an absent one).
fn with_fields(mut reply: Value, outcome: &Value, keys: &[&str]) -> Value {
    for key in keys {
        if let Some(value) = outcome.get(*key) {
            reply[*key] = value.clone();
        }
    }
    reply
}

impl Ledger {
    /// The family, with the snapshot route wired; Rust starts this board at no listener.
    #[must_use]
    pub fn new(services: Arc<Services>) -> Arc<Self> {
        let ledger = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let counted = weak.clone();
            let count: CountFn = Arc::new(move || {
                counted
                    .upgrade()
                    .map(|ledger| lock(&ledger.subscribers).len())
            });
            let caller = Arc::clone(&services);
            let send: SendFn = Arc::new(move |count| {
                let services = Arc::clone(&caller);
                Box::pin(async move {
                    let call = services.call("ledger.watch", json!([count]), WATCH_WAIT);
                    if let Err(error) = call.await {
                        eprintln!("[Pixel Agents] rust ledger.watch failed: {error}");
                    }
                })
            });
            Self {
                services,
                subscribers: Mutex::default(),
                watch: WatchSender::start(count, send),
            }
        });
        let route = Arc::downgrade(&ledger);
        ledger.services.on(
            "ledger.snapshot",
            Arc::new(move |message: &Value| {
                let Some(ledger) = route.upgrade() else {
                    return;
                };
                let targets: Vec<_> = lock(&ledger.subscribers).values().cloned().collect();
                for out in targets {
                    out.reply(message.clone());
                }
            }),
        );
        ledger.watch.changed();
        ledger
    }

    /// A privileged socket opened: it gets every ledger snapshot from now on.
    pub fn subscribe(self: &Arc<Self>, socket_id: &str, out: &Arc<dyn Outbound>) {
        lock(&self.subscribers).insert(socket_id.to_owned(), Arc::clone(out));
        self.watch.changed();
    }

    /// The socket closed.
    pub fn unsubscribe(self: &Arc<Self>, socket_id: &str) {
        if lock(&self.subscribers).remove(socket_id).is_some() {
            self.watch.changed();
        }
    }

    /// One privileged ledger request; a failure answers `LEDGER_REASON_COMMAND_FAILED`.
    pub fn handle(self: &Arc<Self>, msg: Map<String, Value>, out: Arc<dyn Outbound>) {
        let ledger = Arc::clone(self);
        tokio::spawn(async move {
            let request_id = msg
                .get("requestId")
                .and_then(Value::as_str)
                .unwrap_or(FALLBACK_REQUEST_ID)
                .to_owned();
            match ledger.run(&msg, &request_id).await {
                Ok(Some(reply)) => out.reply(reply),
                Ok(None) => {}
                Err(error) => {
                    eprintln!(
                        "[ledger] request failed {}: {error}",
                        crate::ingress::loggable_type(&text(&msg, "type"))
                    );
                    out.reply(command_result(&request_id, false, REASON_COMMAND_FAILED));
                }
            }
        });
    }

    async fn call(&self, method: &str, args: Value) -> Result<Value, pa_rpc::RpcError> {
        self.services
            .call(&format!("ledger.{method}"), args, CALL_WAIT)
            .await
    }

    async fn run(
        &self,
        msg: &Map<String, Value>,
        rid: &str,
    ) -> Result<Option<Value>, pa_rpc::RpcError> {
        let kind = text(msg, "type");
        let reply = match kind.as_str() {
            "ledgerViewRequest" => {
                let view = self.call("getView", json!([])).await?;
                json!({ "type": "ledgerSnapshot", "requestId": rid, "view": view })
            }
            "ledgerOpenSpecRequest" => {
                let view = self.call("getView", json!([])).await?;
                let sources = open_spec_sources(&view);
                let changes = tokio::task::spawn_blocking(move || list_open_spec_changes(&sources))
                    .await
                    .unwrap_or_default();
                json!({ "type": "ledgerOpenSpecSnapshot", "requestId": rid, "changes": changes })
            }
            "ledgerOpenSpecFileRequest" => self.open_spec_file(msg, rid).await?,
            "ledgerTimelineRequest" => {
                let window = msg.get("windowMinutes").and_then(Value::as_f64);
                let Some(window) = window.filter(|w| TIMELINE_WINDOWS.contains(w)) else {
                    return Ok(Some(command_result(rid, false, REASON_BAD_WINDOW)));
                };
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "one of the four listed windows"
                )]
                let timeline = self.call("timeline", json!([window as i64])).await?;
                json!({ "type": "ledgerTimeline", "requestId": rid, "timeline": timeline })
            }
            "ledgerCoordinationRequest" => self.call("coordination", json!([rid])).await?,
            "ledgerToolUsageRequest" => {
                let refresh = msg.get("refresh") == Some(&Value::Bool(true));
                self.call("toolUsage", json!([rid, refresh])).await?
            }
            "ledgerFileDiffRequest" => {
                let (worktree, path) = (text(msg, "worktree"), text(msg, "path"));
                let outcome = self.call("fileDiff", json!([worktree, path])).await?;
                let reply = json!({ "type": "ledgerFileDiff", "requestId": rid, "worktree": worktree, "path": path });
                with_fields(reply, &outcome, &["ok", "diff", "truncated", "reason"])
            }
            "ledgerFileHistoryRequest" => {
                let path = text(msg, "path");
                if path.is_empty() {
                    return Ok(Some(json!({
                        "type": "ledgerFileHistory", "requestId": rid, "path": path,
                        "entries": [], "reason": "Đường dẫn tệp không hợp lệ.",
                    })));
                }
                let outcome = self.call("fileHistory", json!([path])).await?;
                let reply = json!({ "type": "ledgerFileHistory", "requestId": rid, "path": path });
                with_fields(reply, &outcome, &["entries", "reason"])
            }
            "ledgerSendMessage" => {
                let outcome = self
                    .call(
                        "sendMessage",
                        json!([text(msg, "sessionId"), text(msg, "text")]),
                    )
                    .await?;
                let reply = json!({ "type": "ledgerCommandResult", "requestId": rid });
                with_fields(reply, &outcome, &["ok", "reason", "delivered"])
            }
            _ => return Ok(None),
        };
        Ok(Some(reply))
    }

    async fn open_spec_file(
        &self,
        msg: &Map<String, Value>,
        rid: &str,
    ) -> Result<Value, pa_rpc::RpcError> {
        let (worktree, change_id) = (text(msg, "worktree"), text(msg, "changeId"));
        let file = msg
            .get("file")
            .and_then(Value::as_str)
            .filter(|f| OPEN_SPEC_FILES.contains(f))
            .map(str::to_owned);
        let Some(file) = file.filter(|_| !worktree.is_empty() && !change_id.is_empty()) else {
            return Ok(command_result(
                rid,
                false,
                "Yêu cầu mở tệp OpenSpec không hợp lệ.",
            ));
        };
        let view = self.call("getView", json!([])).await?;
        let tracked = open_spec_sources(&view)
            .iter()
            .any(|source| source.worktree == worktree);
        let base = json!({ "type": "ledgerOpenSpecFile", "requestId": rid, "worktree": worktree, "changeId": change_id, "file": file });
        if !tracked {
            let mut reply = base;
            reply["ok"] = json!(false);
            reply["content"] = json!("");
            reply["reason"] = json!("Worktree không còn được theo dõi.");
            return Ok(reply);
        }
        let (dir, id, name) = (worktree.clone(), change_id.clone(), file.clone());
        let content = tokio::task::spawn_blocking(move || read_open_spec_file(&dir, &id, &name))
            .await
            .unwrap_or(None);
        let mut reply = base;
        reply["ok"] = json!(content.is_some());
        reply["content"] = json!(content.as_deref().unwrap_or(""));
        if content.is_none() {
            reply["reason"] = json!("Không đọc được tệp OpenSpec.");
        }
        Ok(reply)
    }
}

/// One worktree the `OpenSpec` list reads (`OpenSpecWorktreeSource`).
#[derive(Debug, Clone)]
struct Source {
    repo: Value,
    repo_name: Value,
    worktree: String,
    worktree_name: Value,
    branch: Value,
}

fn open_spec_sources(view: &Value) -> Vec<Source> {
    let mut out = Vec::new();
    for repo in view["repos"].as_array().into_iter().flatten() {
        for worktree in repo["worktrees"].as_array().into_iter().flatten() {
            out.push(Source {
                repo: repo["repo"].clone(),
                repo_name: repo["name"].clone(),
                worktree: worktree["path"].as_str().unwrap_or("").to_owned(),
                worktree_name: worktree["name"].clone(),
                branch: worktree.get("branch").cloned().unwrap_or(Value::Null),
            });
        }
    }
    out
}

/// `/^[A-Za-z0-9][A-Za-z0-9._-]*$/`.
fn is_change_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// `lstat(path).isDirectory()`: a link is not followed.
fn is_directory(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn read_markdown_file(path: &Path) -> Option<String> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_OPEN_SPEC_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `openspec/changes` under `worktree` when every level is a real directory.
fn changes_dir(worktree: &Path) -> Option<PathBuf> {
    let open_spec = worktree.join("openspec");
    let changes = open_spec.join("changes");
    (is_directory(worktree) && is_directory(&open_spec) && is_directory(&changes))
        .then_some(changes)
}

/// `localeCompare` for change folder names: case-insensitive first, lower case first on a tie.
fn locale_order(left: &str, right: &str) -> Ordering {
    left.to_lowercase()
        .cmp(&right.to_lowercase())
        .then_with(|| right.cmp(left))
}

/// `resolve` then the Windows key: the absolute path, lower-cased on Windows.
fn resolved(path: &str) -> (String, String) {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
    let text = absolute.to_string_lossy().into_owned();
    let key = if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.clone()
    };
    (text, key)
}

/// `listOpenSpecChanges`.
fn list_open_spec_changes(sources: &[Source]) -> Vec<Value> {
    let mut unique: Vec<(String, Source)> = Vec::new();
    for source in sources.iter().filter(|s| !s.worktree.is_empty()) {
        let (absolute, key) = resolved(&source.worktree);
        if !unique.iter().any(|(k, _)| *k == key) {
            unique.push((
                key,
                Source {
                    worktree: absolute,
                    ..source.clone()
                },
            ));
        }
    }
    let mut changes = Vec::new();
    for (_, source) in unique {
        let Some(dir) = changes_dir(Path::new(&source.worktree)) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<(String, bool)> = entries
            .filter_map(Result::ok)
            .map(|e| {
                let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
                (e.file_name().to_string_lossy().into_owned(), is_dir)
            })
            .collect();
        names.sort_by(|a, b| locale_order(&a.0, &b.0));
        for (name, is_dir) in names {
            if !is_dir || !is_change_id(&name) {
                continue;
            }
            changes.push(change_entry(&source, &dir.join(&name), &name));
        }
    }
    changes
}

fn change_entry(source: &Source, dir: &Path, id: &str) -> Value {
    let proposal = read_markdown_file(&dir.join("proposal.md"));
    let tasks = read_markdown_file(&dir.join("tasks.md"));
    let handoff = read_markdown_file(&dir.join("handoff.md"));
    let (completed, total) = parse_open_spec_tasks(tasks.as_deref().unwrap_or(""));
    let percent = if total == 0 {
        Value::Null
    } else {
        #[expect(clippy::cast_precision_loss, reason = "task counts are small")]
        let share = (completed as f64 / total as f64) * 100.0;
        #[expect(clippy::cast_possible_truncation, reason = "a percentage")]
        let rounded = share.round() as i64;
        json!(rounded)
    };
    json!({
        "repo": source.repo, "repoName": source.repo_name, "worktree": source.worktree,
        "worktreeName": source.worktree_name, "branch": source.branch, "id": id,
        "summary": proposal.as_deref().map_or_else(|| "—".to_owned(), proposal_summary),
        "completedTasks": completed, "totalTasks": total, "progressPercent": percent,
        "hasProposal": proposal.is_some(), "hasTasks": tasks.is_some(), "hasHandoff": handoff.is_some(),
    })
}

/// `readOpenSpecFile`.
fn read_open_spec_file(worktree: &str, change_id: &str, file: &str) -> Option<String> {
    if !is_change_id(change_id) || !OPEN_SPEC_FILES.contains(&file) {
        return None;
    }
    let change = changes_dir(Path::new(worktree))?.join(change_id);
    if !is_directory(&change) {
        return None;
    }
    read_markdown_file(&change.join(file))
}

/// A fence line (three or more backticks or tildes after any indent, as
/// `parseOpenSpecTasks` reads it): the marker, its run and the rest of the line.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let rest = line.trim_start();
    let marker = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let run = rest.chars().take_while(|c| *c == marker).count();
    (run >= 3).then(|| (marker, run, &rest[run..]))
}

/// `/^\s*[-*+]\s+\[([ xX])\](?:\s|$)/`: the box's mark.
fn task_mark(line: &str) -> Option<char> {
    let rest = line.trim_start();
    let rest = rest.strip_prefix(['-', '*', '+'])?;
    let trimmed = rest.trim_start();
    if trimmed.len() == rest.len() {
        return None;
    }
    let mut chars = trimmed.chars();
    let (open, mark, close) = (chars.next()?, chars.next()?, chars.next()?);
    let after = chars.next();
    (open == '['
        && close == ']'
        && matches!(mark, ' ' | 'x' | 'X')
        && after.is_none_or(char::is_whitespace))
    .then_some(mark)
}

/// `parseOpenSpecTasks`: (completed, total), boxes inside fenced code not counted.
fn parse_open_spec_tasks(contents: &str) -> (u64, u64) {
    let (mut in_fence, mut fence_char, mut fence_len) = (false, ' ', 0);
    let (mut completed, mut total) = (0, 0);
    for line in contents.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some((marker, run, rest)) = fence(line) {
            if !in_fence {
                (in_fence, fence_char, fence_len) = (true, marker, run);
            } else if marker == fence_char && run >= fence_len && rest.trim().is_empty() {
                (in_fence, fence_char, fence_len) = (false, ' ', 0);
            }
            continue;
        }
        if in_fence {
            continue;
        }
        if let Some(mark) = task_mark(line) {
            total += 1;
            if mark != ' ' {
                completed += 1;
            }
        }
    }
    (completed, total)
}

/// `/^#{1,6}\s/`.
fn is_heading(line: &str) -> bool {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&hashes) && line[hashes..].starts_with(char::is_whitespace)
}

/// `/^##\s+(summary|why|overview)\b/i`.
fn is_summary_heading(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("##") else {
        return false;
    };
    let word = rest.trim_start();
    if word.len() == rest.len() {
        return false;
    }
    let lower = word.to_lowercase();
    ["summary", "why", "overview"].iter().any(|w| {
        lower.starts_with(w)
            && lower[w.len()..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
    })
}

/// `proposalSummary`: the first paragraph under Summary/Why/Overview (or the top), 240 UTF-16 units.
fn proposal_summary(proposal: &str) -> String {
    let lines: Vec<&str> = proposal
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let heading = lines.iter().position(|l| is_summary_heading(l.trim()));
    let mut start = heading.map_or(0, |h| h + 1);
    while start < lines.len() && (lines[start].trim().is_empty() || is_heading(lines[start].trim()))
    {
        start += 1;
    }
    let mut paragraph: Vec<String> = Vec::new();
    for line in &lines[start.min(lines.len())..] {
        let line = line.trim();
        if line.is_empty() || is_heading(line) {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        let item = line
            .strip_prefix(['-', '*', '+'])
            .filter(|rest| rest.starts_with(char::is_whitespace))
            .map_or(line, str::trim_start);
        paragraph.push(item.to_owned());
    }
    let summary = paragraph
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let units: Vec<u16> = summary.encode_utf16().collect();
    if units.len() <= 240 {
        return if summary.is_empty() {
            "—".to_owned()
        } else {
            summary
        };
    }
    format!("{}…", String::from_utf16_lossy(&units[..237]).trim_end())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    use super::*;

    /// TC-LEDGER-WATCH-01: a slow first `ledger.watch` must not land after a later count.
    #[tokio::test]
    async fn watch_counts_reach_the_slice_in_order_and_end_on_the_current_one() {
        let current = Arc::new(AtomicUsize::new(1));
        let seen: Arc<Mutex<Vec<usize>>> = Arc::default();
        let read = Arc::clone(&current);
        let count: CountFn = Arc::new(move || Some(read.load(AtomicOrdering::SeqCst)));
        let landed = Arc::clone(&seen);
        let send: SendFn = Arc::new(move |count| {
            let landed = Arc::clone(&landed);
            Box::pin(async move {
                // The first call is slow, as a busy loopback can be.
                let delay = if count == 1 { 100 } else { 0 };
                tokio::time::sleep(Duration::from_millis(delay)).await;
                lock(&landed).push(count);
            })
        });
        let sender = WatchSender::start(count, send);
        sender.changed();
        tokio::time::sleep(Duration::from_millis(10)).await;
        current.store(0, AtomicOrdering::SeqCst);
        sender.changed();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(*lock(&seen), vec![1, 0]);
    }

    #[test]
    fn tasks_count_boxes_outside_fences() {
        let text = "- [x] a\n- [ ] b\n```\n- [x] in code\n```\n* [X] c\n-[x] no space\n- [x]tight";
        assert_eq!(parse_open_spec_tasks(text), (2, 3));
    }

    #[test]
    fn the_summary_is_the_paragraph_under_why() {
        let text = "# Title\n\nIntro\n\n## Why\n\n- First line\n  second   line\n\n## What\nrest";
        assert_eq!(proposal_summary(text), "First line second line");
        assert_eq!(proposal_summary("# Only\n"), "—");
        let long = "x".repeat(300);
        assert_eq!(proposal_summary(&long).chars().count(), 238);
    }

    #[test]
    fn change_ids_follow_node() {
        assert!(is_change_id("server-rust_1.2"));
        assert!(!is_change_id(".hidden"));
        assert!(!is_change_id("a b"));
    }

    #[test]
    fn a_change_folder_is_listed_with_its_progress() {
        let root = std::env::temp_dir().join(format!("pa-ledger-{}", std::process::id()));
        let change = root.join("openspec").join("changes").join("c1");
        std::fs::create_dir_all(&change).expect("dirs");
        std::fs::write(change.join("tasks.md"), "- [x] a\n- [ ] b\n- [ ] c\n").expect("tasks");
        std::fs::write(change.join("proposal.md"), "## Summary\nDo it.\n").expect("proposal");
        let source = Source {
            repo: json!("r"),
            repo_name: json!("R"),
            worktree: root.to_string_lossy().into_owned(),
            worktree_name: json!("w"),
            branch: Value::Null,
        };
        let listed = list_open_spec_changes(&[source.clone(), source]);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["summary"], "Do it.");
        assert_eq!(listed[0]["progressPercent"], json!(33));
        assert_eq!(listed[0]["hasHandoff"], false);
        assert_eq!(
            read_open_spec_file(&root.to_string_lossy(), "c1", "tasks.md").as_deref(),
            Some("- [x] a\n- [ ] b\n- [ ] c\n")
        );
        assert_eq!(
            read_open_spec_file(&root.to_string_lossy(), "../x", "tasks.md"),
            None
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
