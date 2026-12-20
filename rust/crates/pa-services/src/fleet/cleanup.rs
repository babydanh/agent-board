//! `cleanupPlan.ts`, `cleanupRunner.ts`, `cleanupService.ts` and `core/src/cleanupBlock.ts`:
//! the cleanup dialog's plan, and one cleanup run at a time per Rust host process.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::consts::{
    CLEANUP_READBACK_GAP, CLEANUP_READBACK_TRIES, CLEANUP_SETTLE_POLL, CLEANUP_SETTLE_TIMEOUT,
    PROTECTED_BRANCHES,
};
use super::error::FleetError;
use super::hub::HubClient;
use super::snapshot::{compute_overlaps, items, number, split_local_reporters, text};
use crate::library::jsre::locale_compare;

const RECENT_MINUTES: f64 = 24.0 * 60.0;
const LOCAL_REPORTER_PREFIX: &str = "local-";
const SETTLED: [&str; 4] = ["success", "failed", "refused", "expired"];

/// One run per host process: a double click or a second window must not queue every command twice.
static RUNNING: AtomicBool = AtomicBool::new(false);

fn normalize(value: &str) -> String {
    value
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

fn bare_branch(branch: &str) -> String {
    let branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
    let branch = branch
        .strip_prefix("refs/remotes/origin/")
        .or_else(|| branch.strip_prefix("origin/"))
        .unwrap_or(branch);
    branch.to_lowercase()
}

fn is_protected(branch: &str) -> bool {
    PROTECTED_BRANCHES.contains(&bare_branch(branch).as_str())
}

fn in_use(path: &str, machine: &Value) -> bool {
    let root = normalize(path);
    items(machine, "sessions")
        .iter()
        .chain(items(machine, "tmux").iter())
        .any(|session| {
            let cwd = text(session, "cwd");
            if cwd.is_empty() {
                return false;
            }
            let at = normalize(cwd);
            at == root || at.starts_with(&format!("{root}/"))
        })
}

/// A checkout of the plan (`CleanupItem`), as the board shows it.
#[derive(Debug, Clone)]
pub(crate) struct Item(pub(crate) Value);

impl Item {
    fn machine(&self) -> &str {
        text(&self.0, "machine")
    }
    fn path(&self) -> &str {
        text(&self.0, "path")
    }
    fn branch(&self) -> Option<&str> {
        self.0.get("branch").and_then(Value::as_str)
    }
    fn weight(&self) -> f64 {
        number(&self.0, "dirty") + number(&self.0, "unpushed")
    }
}

/// `planCleanup`: staging, junk and kept; anything unclear is kept, never junk.
pub(crate) fn plan(machines: &[Value]) -> (Vec<Item>, Vec<Item>, Vec<Item>) {
    let (mut staging, mut junk, mut kept) = (Vec::new(), Vec::new(), Vec::new());
    for machine in machines {
        let Some(guard) = machine.get("guard").filter(|guard| !guard.is_null()) else {
            continue;
        };
        let id = text(machine, "agent_id");
        if id.starts_with(LOCAL_REPORTER_PREFIX)
            || guard.get("machine").and_then(Value::as_str) != Some(id)
        {
            continue;
        }
        for repo in items(guard, "repos") {
            for worktree in items(&repo, "worktrees") {
                let path = text(&worktree, "path");
                if normalize(path) == normalize(text(&repo, "repo")) {
                    continue;
                }
                let field = |key: &str| worktree.get(key).cloned().unwrap_or(Value::Null);
                let item = |reason: String| {
                    Item(json!({
                        "machine": id, "repo": repo.get("repo").cloned().unwrap_or(Value::Null), "path": field("path"),
                        "branch": field("branch"), "dirty": field("dirty"), "unpushed": field("unpushed"),
                        "backedUp": field("backedUp"), "prunable": field("prunable"), "idleDays": field("idleDays"), "reason": reason,
                    }))
                };
                let branch = worktree.get("branch").and_then(Value::as_str);
                let op = worktree.get("op");
                if worktree.get("prunable") == Some(&Value::Bool(true)) {
                    junk.push(item("Thư mục đã mất, chỉ còn bản ghi git".to_owned()));
                } else if op != Some(&Value::Null) {
                    let op = op.map_or_else(
                        || "undefined".to_owned(),
                        |op| op.as_str().map_or_else(|| op.to_string(), str::to_owned),
                    );
                    kept.push(item(format!("Đang {op} dở")));
                } else if worktree.get("dirtyKnown") == Some(&Value::Bool(false)) {
                    kept.push(item("Chưa đọc được trạng thái, giữ lại".to_owned()));
                } else if let Some(branch) = branch.filter(|branch| is_protected(branch)) {
                    kept.push(item(format!("Nhánh {branch} được bảo vệ")));
                } else if branch.is_none() {
                    kept.push(item("HEAD tách rời (không có nhánh), giữ lại".to_owned()));
                } else {
                    let (dirty, unpushed) =
                        (number(&worktree, "dirty"), number(&worktree, "unpushed"));
                    let clean = dirty == 0.0 && unpushed == 0.0;
                    if clean && worktree.get("mergedToMain") == Some(&Value::Bool(true)) {
                        let idle = worktree
                            .get("idleMinutes")
                            .and_then(Value::as_f64)
                            .unwrap_or_else(|| number(&worktree, "idleDays") * 24.0 * 60.0);
                        if in_use(path, machine) {
                            kept.push(item("Đang có phiên làm việc".to_owned()));
                        } else if idle < RECENT_MINUTES {
                            kept.push(item("Vừa thay đổi trong 24 giờ qua".to_owned()));
                        } else {
                            junk.push(item("Đã gộp vào nhánh chính, không còn gì dở".to_owned()));
                        }
                    } else {
                        let reason = if dirty > 0.0 {
                            format!("{} tệp chưa commit", super::snapshot::js_num(dirty))
                        } else if unpushed > 0.0 {
                            format!("{} commit chưa đẩy", super::snapshot::js_num(unpushed))
                        } else {
                            "Nhánh chưa gộp vào nhánh chính".to_owned()
                        };
                        staging.push(item(reason));
                    }
                }
            }
        }
    }
    (staging, junk, kept)
}

/// `buildCleanupPlan`.
pub(crate) async fn build_plan(
    hub: &HubClient,
) -> Result<(Vec<Item>, Vec<Item>, Vec<Item>), FleetError> {
    let response = hub.fetch_fleet().await?;
    let (cloud, _) = split_local_reporters(&response);
    Ok(plan(&items(&cloud, "machines")))
}

fn repo_name(repo: &str) -> String {
    repo.replace('\\', "/")
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// `blockingPairs`: ticked branches of different machines that git cannot merge together.
fn blocking_pairs(staging: &[Item], overlaps: &[Value]) -> Vec<String> {
    let mut names = Vec::new();
    for (i, a) in staging.iter().enumerate() {
        for b in &staging[i + 1..] {
            let repo = repo_name(text(&a.0, "repo"));
            if a.machine() == b.machine() || repo != repo_name(text(&b.0, "repo")) {
                continue;
            }
            let verdicts: Vec<&str> = overlaps
                .iter()
                .filter(|overlap| {
                    let machines = items(overlap, "machines");
                    let has = |name: &str| {
                        machines
                            .iter()
                            .any(|machine| machine.as_str() == Some(name))
                    };
                    repo_name(text(overlap, "repo")) == repo && has(a.machine()) && has(b.machine())
                })
                .map(|overlap| text(overlap, "verdict"))
                .collect();
            if verdicts.contains(&"conflict") || verdicts.contains(&"incomplete") {
                names.push(format!(
                    "{} ↔ {}",
                    a.branch().unwrap_or("null"),
                    b.branch().unwrap_or("null")
                ));
            }
        }
    }
    names
}

/// One progress event (`CleanupEvent`).
pub(crate) type Progress<'a> = &'a (dyn Fn(Value) + Send + Sync);

/// `CleanupSummary` without `blocked` (the board never sends it).
#[derive(Debug, Default)]
pub(crate) struct Summary {
    pub(crate) staged: u32,
    pub(crate) cleaned: u32,
    pub(crate) failed: u32,
    pub(crate) skipped: u32,
    pub(crate) refused: Option<String>,
}

impl Summary {
    pub(crate) fn message(&self, request_id: &str) -> Value {
        let mut done = json!({
            "type": "fleetCleanupDone", "requestId": request_id, "ok": self.failed == 0 && self.refused.is_none(),
            "staged": self.staged, "cleaned": self.cleaned, "failed": self.failed, "skipped": self.skipped,
        });
        if let Some(refused) = &self.refused {
            done["refused"] = Value::from(refused.as_str());
        }
        done
    }

    fn refused(reason: String) -> Self {
        Self {
            refused: Some(reason),
            ..Self::default()
        }
    }
}

/// Clears the process-wide flag however the run ends, an abort included.
struct RunningGuard;

impl Drop for RunningGuard {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

struct Run<'a> {
    hub: &'a HubClient,
    progress: Progress<'a>,
    tally: Summary,
}

impl Run<'_> {
    fn emit(&mut self, step: &str, item: &Item, status: &str, detail: Option<&str>) {
        let mut event = json!({ "step": step, "machine": item.machine(), "path": item.path(), "branch": item.0.get("branch").cloned().unwrap_or(Value::Null), "status": status });
        if let Some(detail) = detail {
            event["detail"] = Value::from(detail);
        }
        (self.progress)(event);
        match status {
            "failed" => self.tally.failed += 1,
            "skipped" => self.tally.skipped += 1,
            _ => {}
        }
    }

    async fn settle(&self, id: &str) -> Result<(String, Option<String>), FleetError> {
        let deadline = std::time::Instant::now() + CLEANUP_SETTLE_TIMEOUT;
        loop {
            let rows = self.hub.history().await?;
            if let Some(row) = rows.iter().find(|row| text(row, "id") == id)
                && SETTLED.contains(&text(row, "state"))
            {
                return Ok((
                    text(row, "state").to_owned(),
                    row.get("detail").and_then(Value::as_str).map(str::to_owned),
                ));
            }
            if std::time::Instant::now() >= deadline {
                return Ok((
                    "expired".to_owned(),
                    Some("Máy chưa trả lời lệnh trong thời gian chờ.".to_owned()),
                ));
            }
            tokio::time::sleep(CLEANUP_SETTLE_POLL).await;
        }
    }

    async fn command(&mut self, step: &str, item: &Item, input: Value) -> (String, Option<String>) {
        self.emit(step, item, "running", None);
        let outcome = async {
            let id = self.hub.queue(&input).await?;
            self.settle(&id).await
        };
        outcome.await.unwrap_or_else(|error| {
            let message = match error {
                FleetError::Unavailable => "Fleet is not configured.".to_owned(),
                FleetError::CommandKey(message)
                | FleetError::Cloud(_, message)
                | FleetError::Other(message) => message,
            };
            ("failed".to_owned(), Some(message))
        })
    }

    fn fail(&mut self, step: &str, item: &Item, outcome: &(String, Option<String>)) -> bool {
        let status = if outcome.0 == "refused" && step == "clean" {
            "skipped"
        } else {
            "failed"
        };
        self.emit(
            step,
            item,
            status,
            Some(outcome.1.as_deref().unwrap_or(&outcome.0)),
        );
        false
    }

    async fn stage_one(&mut self, item: &Item) -> bool {
        let (machine, path, branch) = (
            item.machine(),
            item.path(),
            item.branch().unwrap_or_default(),
        );
        let steps = [
            (
                "backup",
                json!({ "target": machine, "verb": "snapshot-push", "args": { "path": path } }),
            ),
            (
                "tests",
                json!({ "target": machine, "verb": "run-tests", "args": { "branch": branch } }),
            ),
            (
                "staging",
                json!({ "target": machine, "verb": "staging-sync", "args": { "branch": branch } }),
            ),
        ];
        for (step, input) in steps {
            let outcome = self.command(step, item, input).await;
            if outcome.0 != "success" {
                return self.fail(step, item, &outcome);
            }
            self.emit(step, item, "ok", outcome.1.as_deref());
        }
        self.emit("readback", item, "running", None);
        for _ in 0..CLEANUP_READBACK_TRIES {
            let staged = self.hub.fetch_fleet().await.is_ok_and(|response| {
                items(&response, "machines")
                    .iter()
                    .find(|candidate| text(candidate, "agent_id") == machine)
                    .is_some_and(|found| {
                        items(found, "repos").iter().any(|repo| {
                            text(repo, "path") == path
                                && repo.get("staged") == Some(&Value::Bool(true))
                        })
                    })
            });
            if staged {
                self.emit("readback", item, "ok", None);
                self.tally.staged += 1;
                return true;
            }
            tokio::time::sleep(CLEANUP_READBACK_GAP).await;
        }
        let detail = format!("{branch}: chưa thấy trên staging, không dọn gì thêm");
        self.fail("readback", item, &("failed".to_owned(), Some(detail)))
    }

    async fn clean_one(&mut self, item: &Item) {
        let backup = self.command("backup", item, json!({ "target": item.machine(), "verb": "snapshot-push", "args": { "path": item.path() } })).await;
        if backup.0 != "success" {
            self.fail("backup", item, &backup);
            return;
        }
        self.emit("backup", item, "ok", backup.1.as_deref());
        let mut args = json!({ "path": item.path() });
        if let Some(branch) = item.branch() {
            args["branch"] = Value::from(branch);
        }
        let removed = self
            .command(
                "clean",
                item,
                json!({ "target": item.machine(), "verb": "clean-worktree", "args": args }),
            )
            .await;
        if removed.0 != "success" {
            self.fail("clean", item, &removed);
            return;
        }
        self.emit("clean", item, "ok", removed.1.as_deref());
        self.tally.cleaned += 1;
    }
}

fn pick_matches(plan: &[Item], wanted: &Value, with_branch: bool) -> Option<Item> {
    plan.iter()
        .find(|item| {
            item.machine() == text(wanted, "machine")
                && item.path() == text(wanted, "path")
                && (!with_branch || item.branch() == wanted.get("branch").and_then(Value::as_str))
        })
        .cloned()
}

/// `startCleanup`: the picks resolved against a fresh plan, then `runCleanup`.
pub(crate) async fn start(
    hub: &HubClient,
    staging: &[Value],
    junk: &[Value],
    progress: Progress<'_>,
) -> Result<Summary, FleetError> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Ok(Summary::refused(
            "Đang có một lượt dọn khác chạy.".to_owned(),
        ));
    }
    let _guard = RunningGuard;
    let response = hub.fetch_fleet().await?;
    let (cloud, _) = split_local_reporters(&response);
    let machines = items(&cloud, "machines");
    let (plan_staging, plan_junk, _) = plan(&machines);
    let mut picked = (Vec::new(), Vec::new());
    for wanted in staging {
        let Some(found) = pick_matches(&plan_staging, wanted, true) else {
            return Ok(Summary::refused(format!(
                "Nhánh {} không còn trong kế hoạch, hãy tải lại kế hoạch.",
                text(wanted, "branch")
            )));
        };
        picked.0.push(found);
    }
    for wanted in junk {
        let Some(found) = pick_matches(&plan_junk, wanted, false) else {
            return Ok(Summary::refused(format!(
                "Thư mục {} không còn là rác, hãy tải lại kế hoạch.",
                text(wanted, "path")
            )));
        };
        picked.1.push(found);
    }
    let overlaps = compute_overlaps(&machines, &[], wall_now());
    Ok(run_cleanup(hub, picked.0, picked.1, &overlaps, progress).await)
}

fn wall_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

fn selection_error(staging: &[Item], junk: &[Item]) -> Option<String> {
    if let Some(item) = staging
        .iter()
        .chain(junk)
        .find(|item| item.machine().starts_with(LOCAL_REPORTER_PREFIX))
    {
        return Some(format!(
            "Máy {} không nhận lệnh dọn qua hub.",
            item.machine()
        ));
    }
    for item in staging {
        match item.branch() {
            None => return Some(format!("Nhánh của {} không xác định.", item.path())),
            Some(branch) if is_protected(branch) => {
                return Some(format!("Nhánh {branch} được bảo vệ, không đưa qua đây."));
            }
            Some(_) => {}
        }
    }
    None
}

/// `runCleanup`: one branch at a time, the smallest first; the first failure stops the rest.
async fn run_cleanup(
    hub: &HubClient,
    staging: Vec<Item>,
    junk: Vec<Item>,
    overlaps: &[Value],
    progress: Progress<'_>,
) -> Summary {
    if let Some(refused) = selection_error(&staging, &junk) {
        return Summary::refused(refused);
    }
    let blocked = blocking_pairs(&staging, overlaps);
    if !blocked.is_empty() {
        return Summary::refused(format!(
            "Các nhánh này chưa gộp được với nhau: {}",
            blocked.join("; ")
        ));
    }
    let mut run = Run {
        hub,
        progress,
        tally: Summary::default(),
    };
    let mut order = staging;
    order.sort_by(|a, b| {
        a.weight()
            .total_cmp(&b.weight())
            .then_with(|| locale_compare(a.path(), b.path()))
    });
    let mut halted: Option<String> = None;
    for item in &order {
        if let Some(reason) = &halted {
            let reason = reason.clone();
            run.emit("staging", item, "skipped", Some(&reason));
            continue;
        }
        if !run.stage_one(item).await {
            halted = Some(format!(
                "Dừng vì {} chưa lên staging",
                item.branch().unwrap_or("null")
            ));
        }
    }
    for item in &junk {
        match &halted {
            Some(reason) => {
                let reason = reason.clone();
                run.emit("clean", item, "skipped", Some(&reason));
            }
            None => run.clean_one(item).await,
        }
    }
    run.tally
}
