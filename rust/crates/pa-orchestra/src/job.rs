//! One subagent's work: its wire job, how Claude names it, and its log.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::wire::{Job, JobState, LogKind, LogLine};

/// Log lines kept per job.
const MAX_LOG_LINES: usize = 500;
/// Bytes kept of one log line.
const MAX_LINE_BYTES: usize = 2048;
const MAX_REPORT_BYTES: usize = 8 * 1024;
const MAX_TITLE_BYTES: usize = 200;
const TAIL_LINES: usize = 3;
const TAIL_BYTES: usize = 200;

/// What is remembered of a job after it left the list: the app's own record of what it made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Child {
    /// The job's id.
    pub job: String,
    /// Its short name.
    pub title: String,
    /// Where it stood last.
    pub state: JobState,
    /// Claude's name of the subagent, to go on with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Its own worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The branch of that worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// When it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
}

/// A worktree this app had made, and for which conductor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    /// The conductor's name.
    pub project: String,
    /// The conductor's folder.
    pub root: String,
    /// The job that has the worktree.
    pub child: Child,
}

/// A job's title: the model's words, shown on a card and quoted in messages of the user's, so one
/// line that cannot close its quote.
pub fn title_of(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .collect();
    let words: Vec<&str> = words.into_iter().filter(|word| !word.is_empty()).collect();
    clip(&words.join(" ").replace('"', "'"), MAX_TITLE_BYTES)
}

/// A child's words as one line that cannot close its quote, capped.
pub(crate) fn report_of(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    clip(&words.join(" ").replace('"', "'"), MAX_REPORT_BYTES)
}

/// A job and what the wire does not show.
#[derive(Debug)]
pub struct Entry {
    pub wire: Job,
    /// Claude's names of the subagent, once it started.
    pub task: Option<String>,
    pub tool_use: Option<String>,
    /// Claude goes on while it runs, so its end comes as a notification.
    pub background: bool,
    /// The user asked to stop it, so however it ends it was stopped.
    pub stopping: bool,
    /// The user asked to go on with it and its subagent has not started yet.
    pub resuming: bool,
    log: VecDeque<LogLine>,
    last_seq: u64,
}

impl Entry {
    pub fn new(wire: Job) -> Self {
        Self {
            wire,
            task: None,
            tool_use: None,
            background: true,
            stopping: false,
            resuming: false,
            log: VecDeque::new(),
            last_seq: 0,
        }
    }

    pub fn remembered(&self) -> Child {
        Child {
            job: self.wire.id.clone(),
            title: self.wire.title.clone(),
            state: self.wire.state,
            task: self.task.clone(),
            folder: self.wire.folder.clone(),
            branch: self.wire.branch.clone(),
            ended_at: self.wire.ended_at,
        }
    }

    /// A planned job, not started.
    pub fn waiting(id: String, title: &str, after: Vec<String>) -> Self {
        Self::new(Job {
            id,
            title: title_of(title),
            after,
            state: JobState::Wait,
            tail: Vec::new(),
            to: None,
            report: None,
            changes: None,
            proofs: Vec::new(),
            steps: Vec::new(),
            waits: None,
            ask: None,
            started_at: None,
            ended_at: None,
            folder: None,
            branch: None,
            error: None,
            machine: None,
            reason: None,
            consent: None,
            model: None,
            task: None,
        })
    }

    pub fn start(&mut self, now: i64) {
        self.wire.state = JobState::Run;
        self.wire.started_at.get_or_insert(now);
        self.wire.ended_at = None;
        self.wire.error = None;
        self.stopping = false;
        self.resuming = false;
    }

    /// Keeps why it failed; an empty reason says nothing.
    pub fn blame(&mut self, why: Option<&str>) {
        let why = why.map(str::trim).filter(|why| !why.is_empty());
        if let Some(why) = why {
            self.wire.error = Some(clip(why, TAIL_BYTES));
        }
    }

    /// Whether another conductor or machine has it and it is not over: the user pressed for it,
    /// and nothing but the user's stop takes it away.
    pub fn is_away(&self) -> bool {
        (self.wire.machine.is_some() || self.wire.to.is_some()) && !self.over()
    }

    /// Whether it has ended, one way or another.
    pub fn over(&self) -> bool {
        use JobState::{Done, Failed, Stopped};
        matches!(self.wire.state, Done | Failed | Stopped)
    }

    pub fn end(&mut self, state: JobState, now: i64) {
        self.resuming = false;
        // One that finished before the stop reached it is done.
        let stopping = std::mem::take(&mut self.stopping);
        let state = if stopping && state != JobState::Done {
            JobState::Stopped
        } else {
            state
        };
        if state != JobState::Failed {
            self.wire.error = None;
        }
        self.wire.state = state;
        if self.wire.started_at.is_some() {
            self.wire.ended_at = Some(now);
        }
    }

    pub fn log(&mut self, kind: LogKind, text: &str, now: i64) {
        self.log_traced(kind, text, now, None);
    }

    /// The same for a call or its result, which the trace keeps whole under `trace`.
    pub fn log_traced(&mut self, kind: LogKind, text: &str, now: i64, trace: Option<String>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.last_seq += 1;
        if self.log.len() == MAX_LOG_LINES {
            self.log.pop_front();
        }
        self.log.push_back(LogLine {
            seq: self.last_seq,
            at: now,
            kind,
            text: clip(text, MAX_LINE_BYTES),
            trace,
        });
        if self.wire.tail.len() == TAIL_LINES {
            self.wire.tail.remove(0);
        }
        let first = text.lines().next().unwrap_or(text);
        self.wire.tail.push(clip(first, TAIL_BYTES));
    }

    /// The kept lines after `after`, and whether they replace what the reader has (it has nothing
    /// yet, or missed lines that are gone).
    pub fn log_since(&self, after: u64) -> (bool, Vec<LogLine>) {
        let oldest = self.log.front().map_or(self.last_seq + 1, |line| line.seq);
        let reset = after == 0 || after + 1 < oldest;
        let lines = self.log.iter().filter(|line| line.seq > after);
        (reset, lines.cloned().collect())
    }
}

/// At most `max` bytes of `text`, cut between characters, with a mark where it was cut.
pub fn clip(text: &str, max: usize) -> String {
    const MARK: &str = "…";
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max - MARK.len();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{MARK}", &text[..end])
}

/// The part of a call's input that tells what it does.
pub fn what_of(input: &Value) -> Option<&str> {
    const TELLING: [&str; 8] = [
        "command",
        "file_path",
        "notebook_path",
        "pattern",
        "url",
        "query",
        "description",
        "path",
    ];
    TELLING.iter().find_map(|key| input[*key].as_str())
}

/// What a tool call does, in one line.
pub fn tool_line(name: &str, input: &Value) -> String {
    match (name, what_of(input)) {
        ("Bash" | "PowerShell", Some(command)) => command.to_owned(),
        (_, Some(what)) => format!("{name} {}", file_name(what)),
        (_, None) => name.to_owned(),
    }
}

/// The last part of a path; any other text as it is.
fn file_name(text: &str) -> &str {
    if text.contains([' ', '*']) || text.contains("://") {
        return text;
    }
    text.rsplit(['/', '\\']).next().unwrap_or(text)
}

/// The text of a `tool_result`: a string, or its text blocks.
pub fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => {
            let texts: Vec<&str> = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
            texts.join("\n")
        }
        _ => String::new(),
    }
}
