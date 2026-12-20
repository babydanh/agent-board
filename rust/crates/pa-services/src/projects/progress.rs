//! Port of `server/src/projects/sessionProgress.ts` (what an agent's own
//! transcript says: its todo progress, what the user asked, a cut-off turn, its
//! last answer) and of `transcriptFile`/`assistantText` (`herdr/agentReply.ts`).
//!
//! Scope: one `TranscriptProgress` (inside one `SessionFacts`) per host process,
//! a field of the slice's state: it remembers how far it read each transcript, so
//! a transcript is read once and then only from where the last read stopped.
//! Reads are bounded (the tail of a file first met, 1 MiB chunks, long lines skipped).

use std::collections::{HashMap, VecDeque};
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde_json::{Map, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::paths;
use super::text::{clip, collapse_spaces, js_cut, js_trim};

const CHUNK_BYTES: u64 = 1024 * 1024;
/// A transcript first met is read from this far before its end: older todo lists are stale anyway.
const TAIL_BYTES: u64 = 32 * 1024 * 1024;
/// A line longer than this is skipped unread (a huge tool output); a todo line is a few KB.
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_FILES: usize = 200;
const MAX_CURRENT: usize = 400;
const MAX_BLOCKED: usize = 800;
const MAX_REQUEST: usize = 300;
/// The first request is looked for this far into a transcript read from its tail.
const HEAD_BYTES: u64 = 256 * 1024;
const MAX_INTERRUPTED: usize = 300;
/// How many of the user's newest messages a session row carries for its hover card.
const RECENT_REQUESTS_MAX: usize = 5;
/// Characters of the agent's last answer a session row carries.
const MAX_REPLY: usize = 1200;
// Bounds of `readTodo` (the `CompanySessionInsight` schema).
const MAX_PHASES: usize = 50;
const MAX_TASKS: usize = 200;
const MAX_PHASE_NAME: usize = 200;
const MAX_TASK_TEXT: usize = 400;
const TODO_STATUSES: [&str; 5] = [
    "pending",
    "in_progress",
    "completed",
    "abandoned",
    "blocked",
];
/// Claude Code's own blocks written as user turns.
const CLAUDE_WRAPPERS: [&str; 6] = [
    "<command-",
    "<local-command-",
    "<system-reminder",
    "<user-prompt-submit-hook",
    "<bash-",
    "[Request interrupted by user",
];

/// `ProjectTreeNode['progress']`: done of total, the task in hand, the first blocked one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SessionProgress {
    pub(crate) done: i64,
    pub(crate) total: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) current: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) blocked: Option<String>,
}

/// `TranscriptFacts`: what a transcript says about its session; unset facts are `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TranscriptFacts {
    pub(crate) progress: Option<SessionProgress>,
    pub(crate) request: Option<String>,
    pub(crate) last_request: Option<String>,
    /// The user's newest messages, newest first, at most five.
    pub(crate) recent_requests: Option<Vec<String>>,
    pub(crate) interrupted: Option<String>,
    pub(crate) last_reply: Option<String>,
}

/// One task of a todo list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TodoTask {
    pub(crate) content: String,
    pub(crate) status: String,
    pub(crate) blocker: Option<String>,
}

/// A todo list in the omp shape (phases of tasks), checked and bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Todo {
    pub(crate) phases: Vec<(String, Vec<TodoTask>)>,
}

/// `isRecord`: a JSON object.
fn record(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value?.as_object()
}

fn read_text(source: &Map<String, Value>, key: &str, max: usize) -> Option<String> {
    source.get(key)?.as_str().map(|text| js_cut(text, max))
}

fn read_tasks(value: Option<&Value>) -> Option<Vec<TodoTask>> {
    let tasks = value?.as_array()?;
    Some(
        tasks
            .iter()
            .take(MAX_TASKS)
            .filter_map(Value::as_object)
            .filter_map(|raw| {
                let content = read_text(raw, "content", MAX_TASK_TEXT)?;
                let status = raw
                    .get("status")?
                    .as_str()
                    .filter(|status| TODO_STATUSES.contains(status))?;
                Some(TodoTask {
                    content,
                    status: status.to_owned(),
                    blocker: read_text(raw, "blocker", MAX_TASK_TEXT),
                })
            })
            .collect(),
    )
}

/// `readTodo`.
fn read_todo(phases: Option<&Value>) -> Option<Todo> {
    let phases = phases?.as_array()?;
    Some(Todo {
        phases: phases
            .iter()
            .take(MAX_PHASES)
            .filter_map(Value::as_object)
            .filter_map(|raw| {
                Some((
                    read_text(raw, "name", MAX_PHASE_NAME)?,
                    read_tasks(raw.get("tasks"))?,
                ))
            })
            .collect(),
    })
}

/// The todo list one transcript line writes, or `None` when it writes none.
pub(crate) fn todo_from_transcript_line(line: &str) -> Option<Todo> {
    let omp = line.contains(r#""toolName":"todo""#) && line.contains(r#""role":"toolResult""#);
    let claude = line.contains(r#""name":"TodoWrite""#);
    if !omp && !claude {
        return None;
    }
    let entry: Value = serde_json::from_str(line).ok()?;
    let message = record(entry.get("message"))?;
    if omp {
        return read_todo(record(message.get("details"))?.get("phases"));
    }
    let call = message
        .get("content")?
        .as_array()?
        .iter()
        .rev()
        .find_map(|part| {
            let part = part.as_object()?;
            let is_call = part.get("type").and_then(Value::as_str) == Some("tool_use")
                && part.get("name").and_then(Value::as_str) == Some("TodoWrite");
            is_call.then_some(part)
        });
    let input = record(call?.get("input"))?;
    let phase = serde_json::json!([{"name": "Todo", "tasks": input.get("todos")}]);
    read_todo(Some(&phase))
}

/// Text parts of a message content array.
fn text_parts(content: &[Value]) -> Vec<&str> {
    content
        .iter()
        .filter_map(Value::as_object)
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect()
}

/// `text.replace(/<\/?pasted_content[^>]*>/g, ' ')`.
fn unwrap_pasted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let tag = after.strip_prefix('/').unwrap_or(after);
        let close = tag
            .strip_prefix("pasted_content")
            .and_then(|body| body.find('>').map(|end| (body, end)));
        out.push_str(&rest[..start]);
        if let Some((body, end)) = close {
            out.push(' ');
            let consumed = body.as_ptr() as usize - rest.as_ptr() as usize + end + 1;
            rest = &rest[consumed..];
        } else {
            out.push('<');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The text the user typed on this line, or `None` for anything else.
pub(crate) fn request_from_transcript_line(line: &str) -> Option<String> {
    if !line.contains(r#""role":"user""#) {
        return None;
    }
    let entry: Value = serde_json::from_str(line).ok()?;
    let entry = entry.as_object()?;
    let flagged = |key: &str| entry.get(key) == Some(&Value::Bool(true));
    let system = entry.get("promptSource").and_then(Value::as_str) == Some("system");
    if flagged("isSidechain") || flagged("isMeta") || flagged("isCompactSummary") || system {
        return None;
    }
    let message = record(entry.get("message"))?;
    if message.get("role").and_then(Value::as_str) != Some("user") {
        return None;
    }
    let kind = entry.get("type").and_then(Value::as_str);
    // omp tags what the user typed; its injected notices carry another attribution.
    if kind == Some("message") && message.get("attribution").and_then(Value::as_str) != Some("user")
    {
        return None;
    }
    if kind != Some("message") && kind != Some("user") {
        return None;
    }
    let parts = match message.get("content") {
        Some(Value::String(text)) => vec![text.as_str()],
        Some(Value::Array(content)) => text_parts(content),
        _ => Vec::new(),
    };
    let text = collapse_spaces(&unwrap_pasted(&parts.join(" ")));
    let text = js_trim(&text);
    if text.is_empty()
        || CLAUDE_WRAPPERS
            .iter()
            .any(|wrapper| text.starts_with(wrapper))
    {
        return None;
    }
    Some(clip(text, MAX_REQUEST))
}

/// How the agent turn on a line ended (`turnErrorFromTranscriptLine`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TurnEnd {
    /// Not an agent message of the session (Node's `undefined`).
    NotAgent,
    /// An agent message that ended any other way (Node's `null`).
    Ended,
    /// The error that cut the turn off.
    Error(String),
}

pub(crate) fn turn_error_from_transcript_line(line: &str) -> TurnEnd {
    if !line.contains(r#""role":"assistant""#) || line.contains(r#""isSidechain":true"#) {
        return TurnEnd::NotAgent;
    }
    // Only a line that names an error is parsed: any other agent message simply ended.
    if !line.contains(r#""isApiErrorMessage":true"#) && !line.contains(r#""stopReason":"error""#) {
        return TurnEnd::Ended;
    }
    let Ok(Value::Object(entry)) = serde_json::from_str::<Value>(line) else {
        return TurnEnd::NotAgent;
    };
    let Some(message) = record(entry.get("message"))
        .filter(|message| message.get("role").and_then(Value::as_str) == Some("assistant"))
    else {
        return TurnEnd::NotAgent;
    };
    let text = if message.get("stopReason").and_then(Value::as_str) == Some("error") {
        message
            .get("errorMessage")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    } else if entry.get("isApiErrorMessage") == Some(&Value::Bool(true)) {
        match message.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(content)) => text_parts(content).join(" "),
            _ => String::new(),
        }
    } else {
        return TurnEnd::Ended;
    };
    let text = collapse_spaces(&text);
    let text = js_trim(&text);
    TurnEnd::Error(clip(
        if text.is_empty() {
            "lỗi không rõ"
        } else {
            text
        },
        MAX_INTERRUPTED,
    ))
}

/// The text of an assistant message, from either transcript format; empty when it has none.
pub(crate) fn assistant_text(line: &str) -> String {
    if !line.contains(r#""assistant""#) {
        return String::new();
    }
    let Ok(entry) = serde_json::from_str::<Value>(line) else {
        return String::new();
    };
    let Some(message) = record(entry.get("message")) else {
        return String::new();
    };
    if message.get("role").and_then(Value::as_str) != Some("assistant") {
        return String::new();
    }
    let Some(content) = message.get("content").and_then(Value::as_array) else {
        return String::new();
    };
    js_trim(&text_parts(content).join("\n")).to_owned()
}

/// Done of total (abandoned tasks left out), the task in hand, and the first blocked task.
pub(crate) fn progress_of_todo(todo: &Todo) -> Option<SessionProgress> {
    let tasks: Vec<&TodoTask> = todo
        .phases
        .iter()
        .flat_map(|(_, tasks)| tasks)
        .filter(|task| task.status != "abandoned")
        .collect();
    if tasks.is_empty() {
        return None;
    }
    let first = |status: &str| tasks.iter().find(|task| task.status == status);
    let current = first("in_progress").or_else(|| first("pending"));
    let blocked = first("blocked").map(|task| match task.blocker.as_deref() {
        Some(blocker) if !blocker.is_empty() => format!("{}: {blocker}", task.content),
        _ => task.content.clone(),
    });
    Some(SessionProgress {
        done: i64::try_from(
            tasks
                .iter()
                .filter(|task| task.status == "completed")
                .count(),
        )
        .unwrap_or(i64::MAX),
        total: i64::try_from(tasks.len()).unwrap_or(i64::MAX),
        current: current.map(|task| clip(&task.content, MAX_CURRENT)),
        blocked: blocked.map(|text| clip(&text, MAX_BLOCKED)),
    })
}

/// How a transcript is bounded (`TranscriptLimits`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct TranscriptLimits {
    pub(crate) tail_bytes: u64,
    pub(crate) max_line_bytes: usize,
}

#[derive(Debug, Default)]
struct FileState {
    offset: u64,
    /// Bytes after the last newline read: a line still being written.
    carry: Vec<u8>,
    /// Dropping bytes up to the next newline: the read began mid-line, or the line is too long.
    skipping: bool,
    todo: Option<Todo>,
    request: Option<String>,
    last_request: Option<String>,
    /// The user's newest messages, oldest first.
    recent: VecDeque<String>,
    interrupted: Option<String>,
    last_reply: Option<String>,
}

impl FileState {
    fn read_lines(&mut self, chunk: &[u8], max_line_bytes: usize) {
        let mut bytes = std::mem::take(&mut self.carry);
        bytes.extend_from_slice(chunk);
        let mut start = 0;
        if self.skipping {
            let Some(first) = bytes.iter().position(|&byte| byte == b'\n') else {
                return;
            };
            start = first + 1;
            self.skipping = false;
        }
        let bytes = &bytes[start..];
        let Some(end) = bytes.iter().rposition(|&byte| byte == b'\n') else {
            self.keep_partial(bytes, max_line_bytes);
            return;
        };
        self.keep_partial(&bytes[end + 1..], max_line_bytes);
        // Agent lines are most of a transcript: only the newest one holding text is parsed for the answer.
        let mut reply_lines = Vec::new();
        let text = String::from_utf8_lossy(&bytes[..end]);
        for line in text.split('\n') {
            self.read_line(line, &mut reply_lines);
        }
        if let Some(reply) = reply_lines
            .iter()
            .rev()
            .map(|line| assistant_text(line))
            .find(|reply| !reply.is_empty())
        {
            self.last_reply = Some(reply);
        }
    }

    fn keep_partial(&mut self, rest: &[u8], max_line_bytes: usize) {
        if rest.len() > max_line_bytes {
            self.skipping = true;
        } else {
            self.carry = rest.to_vec();
        }
    }

    fn read_line<'a>(&mut self, line: &'a str, reply_lines: &mut Vec<&'a str>) {
        if let Some(todo) = todo_from_transcript_line(line) {
            self.todo = Some(todo);
        }
        let turn = turn_error_from_transcript_line(line);
        // An error the API wrote in the agent's place, or a subagent's message, is no answer of its own.
        if turn == TurnEnd::Ended && line.contains(r#""type":"text""#) {
            reply_lines.push(line);
        }
        match turn {
            TurnEnd::NotAgent => {}
            TurnEnd::Ended => self.interrupted = None,
            TurnEnd::Error(error) => self.interrupted = Some(error),
        }
        let Some(request) = request_from_transcript_line(line) else {
            return;
        };
        self.last_request = Some(request.clone());
        self.recent.push_back(request.clone());
        if self.recent.len() > RECENT_REQUESTS_MAX {
            self.recent.pop_front();
        }
        self.request.get_or_insert(request);
    }

    fn facts(&self) -> TranscriptFacts {
        TranscriptFacts {
            progress: self.todo.as_ref().and_then(progress_of_todo),
            request: self.request.clone(),
            last_request: self
                .last_request
                .clone()
                .filter(|last| Some(last) != self.request.as_ref()),
            recent_requests: (!self.recent.is_empty())
                .then(|| self.recent.iter().rev().cloned().collect()),
            interrupted: self.interrupted.clone(),
            last_reply: self
                .last_reply
                .as_deref()
                .map(|reply| clip(reply, MAX_REPLY)),
        }
    }
}

type Slot = Arc<tokio::sync::Mutex<Option<FileState>>>;

/// Transcripts being followed, oldest first met first (the first to drop past `MAX_FILES`).
#[derive(Default)]
struct FileTable {
    slots: HashMap<String, Slot>,
    order: VecDeque<String>,
}

/// `createTranscriptProgress`: a reader that remembers how far it read each transcript.
pub(crate) struct TranscriptProgress {
    limits: TranscriptLimits,
    files: Mutex<FileTable>,
}

impl Default for TranscriptProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl TranscriptProgress {
    pub(crate) fn new() -> Self {
        Self::with_limits(TranscriptLimits {
            tail_bytes: TAIL_BYTES,
            max_line_bytes: MAX_LINE_BYTES,
        })
    }

    pub(crate) fn with_limits(limits: TranscriptLimits) -> Self {
        Self {
            limits,
            files: Mutex::new(FileTable::default()),
        }
    }

    fn table(&self) -> std::sync::MutexGuard<'_, FileTable> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn slot(&self, file: &str) -> Slot {
        let mut table = self.table();
        if let Some(slot) = table.slots.get(file) {
            return Arc::clone(slot);
        }
        if table.slots.len() >= MAX_FILES
            && let Some(oldest) = table.order.pop_front()
        {
            table.slots.remove(&oldest);
        }
        let slot = Slot::default();
        table.slots.insert(file.to_owned(), Arc::clone(&slot));
        table.order.push_back(file.to_owned());
        slot
    }

    fn forget(&self, file: &str) {
        let mut table = self.table();
        if table.slots.remove(file).is_some() {
            table.order.retain(|kept| kept != file);
        }
    }

    /// What `file` says now; an unreadable transcript says nothing.
    pub(crate) async fn read(&self, file: &str) -> TranscriptFacts {
        let Ok(metadata) = tokio::fs::metadata(file).await else {
            self.forget(file);
            return TranscriptFacts::default();
        };
        let size = metadata.len();
        let slot = self.slot(file);
        let mut guard = slot.lock().await;
        // A new file is read from its tail; a shorter file was rewritten and is read again.
        if guard.as_ref().is_none_or(|state| size < state.offset) {
            let offset = size.saturating_sub(self.limits.tail_bytes);
            let mut state = FileState {
                offset,
                skipping: offset > 0,
                ..FileState::default()
            };
            if offset > 0 {
                state.request = read_first_request(file, size).await.ok().flatten();
            }
            *guard = Some(state);
        }
        let Some(state) = guard.as_mut() else {
            return TranscriptFacts::default();
        };
        if size > state.offset
            && read_new(file, state, size, self.limits.max_line_bytes)
                .await
                .is_err()
        {
            return TranscriptFacts::default();
        }
        state.facts()
    }
}

async fn read_new(
    file: &str,
    state: &mut FileState,
    size: u64,
    max_line_bytes: usize,
) -> std::io::Result<()> {
    let mut handle = tokio::fs::File::open(file).await?;
    while state.offset < size {
        let length = CHUNK_BYTES.min(size - state.offset);
        handle.seek(SeekFrom::Start(state.offset)).await?;
        let mut chunk = Vec::new();
        (&mut handle).take(length).read_to_end(&mut chunk).await?;
        if chunk.is_empty() {
            break;
        }
        state.offset += u64::try_from(chunk.len()).unwrap_or(length);
        state.read_lines(&chunk, max_line_bytes);
    }
    Ok(())
}

/// The first user message within the head of a transcript whose tail was read.
async fn read_first_request(file: &str, size: u64) -> std::io::Result<Option<String>> {
    let handle = tokio::fs::File::open(file).await?;
    let mut head = Vec::new();
    handle
        .take(HEAD_BYTES.min(size))
        .read_to_end(&mut head)
        .await?;
    let text = String::from_utf8_lossy(&head);
    // The last line of the chunk may be cut: only whole lines count.
    let whole = text.rfind('\n').map_or("", |end| &text[..=end]);
    Ok(whole.split('\n').find_map(request_from_transcript_line))
}

/// `UUID` of agentReply.ts: 8-4-4-4-12 hex digits, either case.
pub(crate) fn is_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, length)| {
            group.len() == length && group.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// What a session's transcript says, the session named by its file or, for a
/// Claude session, by its id (httpServer's `sessionFacts`). One per host process.
pub(crate) struct SessionFacts {
    claude_projects_dir: PathBuf,
    /// Claude transcripts found so far, keyed by projects folder and session id: a session's file does not move.
    claude_files: Mutex<HashMap<String, String>>,
    progress: TranscriptProgress,
}

impl SessionFacts {
    /// Claude Code's projects folder under `home` (`~/.claude/projects`).
    pub(crate) fn new(home: &Path) -> Self {
        Self::with_projects_dir(home.join(".claude").join("projects"))
    }

    pub(crate) fn with_projects_dir(claude_projects_dir: PathBuf) -> Self {
        Self {
            claude_projects_dir,
            claude_files: Mutex::new(HashMap::new()),
            progress: TranscriptProgress::new(),
        }
    }

    /// `transcriptFile`: omp names its file, Claude Code only its session id, whose
    /// file is looked up under the projects folder once.
    pub(crate) async fn transcript_file(&self, file_or_id: &str) -> Option<String> {
        if paths::is_absolute(file_or_id) {
            return Some(file_or_id.to_owned());
        }
        let key = self
            .claude_projects_dir
            .join(file_or_id)
            .to_string_lossy()
            .into_owned();
        let known = self
            .claude_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned();
        if known.is_some() {
            return known;
        }
        let found = self.claude_transcript(file_or_id).await?;
        self.claude_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, found.clone());
        Some(found)
    }

    /// Claude Code keeps a session under the project folder named after its cwd: look in each.
    async fn claude_transcript(&self, session_id: &str) -> Option<String> {
        if !is_uuid(session_id) {
            return None;
        }
        let mut dirs = tokio::fs::read_dir(&self.claude_projects_dir).await.ok()?;
        while let Ok(Some(dir)) = dirs.next_entry().await {
            if !dir.file_type().await.is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let file = dir.path().join(format!("{session_id}.jsonl"));
            if tokio::fs::metadata(&file).await.is_ok() {
                return Some(file.to_string_lossy().into_owned());
            }
        }
        None
    }

    /// `sessionFacts`: the facts of the transcript named, or none when it is unknown.
    pub(crate) async fn facts(&self, file_or_id: &str) -> TranscriptFacts {
        match self.transcript_file(file_or_id).await {
            Some(file) => self.progress.read(&file).await,
            None => TranscriptFacts::default(),
        }
    }
}
