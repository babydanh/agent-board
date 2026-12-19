//! One Antigravity run's state machine (port of the entry logic of `agyRuns.ts`). Same shape as
//! the Claude Code run: the caller owns the process and performs the side effects.

use serde_json::{Map, Value, json};

use super::cli::{DeniedAction, ResultEvent, StreamEvent, parse_stream_line};
use crate::company::claude::cli::clip_text;
use crate::company::claude::run::RunState;

const TIMEOUT_MESSAGE: &str = "Antigravity chạy quá lâu và đã bị dừng.";
const NO_RESULT_MESSAGE: &str = "Antigravity kết thúc nhưng không trả về kết quả.";
const ERROR_RESULT_MESSAGE: &str = "Antigravity gặp lỗi.";
/// Headless agy soft-denies a tool that needs approval and still exits 0 with SUCCESS, an empty
/// response and no change on disk.
const EMPTY_RESPONSE_MESSAGE: &str = "Antigravity không trả lời gì, thường do bị từ chối quyền ghi file hoặc chạy lệnh ở thư mục này. Quyền của agy nằm trong ~/.gemini/antigravity-cli/settings.json.";
const MISSING_MESSAGE: &str = "Không tìm thấy lệnh agy. Cài Antigravity CLI rồi chạy lại.";
const SETTINGS_PATH: &str = "~/.gemini/antigravity-cli/settings.json";
/// Longest error kept on a run, in characters.
const ERROR_MAX_CHARS: usize = 300;

/// The empty-response failure, naming what agy refused when it says so.
#[must_use]
pub fn denied_message(denied: &[DeniedAction]) -> String {
    if denied.is_empty() {
        return EMPTY_RESPONSE_MESSAGE.to_owned();
    }
    let mut kinds: Vec<&str> = Vec::new();
    let mut names: Vec<&str> = Vec::new();
    for entry in denied {
        if !kinds.contains(&entry.action.as_str()) {
            kinds.push(&entry.action);
        }
        if !names.contains(&entry.display_name.as_str()) {
            names.push(&entry.display_name);
        }
    }
    let rules: Vec<String> = kinds
        .iter()
        .map(|kind| format!("\"{kind}(<lệnh>)\" hoặc \"{kind}(regex:...)\""))
        .collect();
    format!(
        "Antigravity bị chặn quyền {} nên không làm được gì. Cho phép đúng lệnh cần chạy trong permissions.allow của {SETTINGS_PATH}, dạng {}.",
        names.join(", "),
        rules.join(", ")
    )
}

/// One run: the state the board reads through `view`.
#[derive(Debug)]
pub struct Run {
    state: RunState,
    started: bool,
    pid: Option<u32>,
    progress: Option<String>,
    result: Option<String>,
    error: Option<String>,
    ended: Option<ResultEvent>,
    conversation_id: Option<String>,
}

impl Run {
    /// A running run that continues `conversation_id` when given.
    #[must_use]
    pub fn new(conversation_id: Option<&str>) -> Self {
        Self {
            state: RunState::Running,
            started: false,
            pid: None,
            progress: None,
            result: None,
            error: None,
            ended: None,
            conversation_id: conversation_id.map(str::to_owned),
        }
    }

    /// The run's state.
    #[must_use]
    pub fn state(&self) -> RunState {
        self.state
    }

    /// Whether the run is still going.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.state == RunState::Running
    }

    /// Records the process id once the process exists.
    pub fn set_pid(&mut self, pid: Option<u32>) {
        self.pid = pid;
    }

    /// The view the board reads, as JSON with the fields Node's view has (unset ones left out).
    #[must_use]
    pub fn view(&self, run_id: &str) -> Value {
        let mut view = Map::new();
        view.insert("runId".to_owned(), json!(run_id));
        view.insert("state".to_owned(), json!(self.state.as_str()));
        view.insert("started".to_owned(), json!(self.started));
        for (key, value) in [
            ("pid", self.pid.map(|pid| json!(pid))),
            ("progress", self.progress.as_ref().map(|text| json!(text))),
            ("result", self.result.as_ref().map(|text| json!(text))),
            ("error", self.error.as_ref().map(|text| json!(text))),
            (
                "conversationId",
                self.conversation_id.as_ref().map(|id| json!(id)),
            ),
        ] {
            if let Some(value) = value {
                view.insert(key.to_owned(), value);
            }
        }
        Value::Object(view)
    }

    fn end(&mut self, state: RunState, result: Option<String>, error: Option<String>) -> bool {
        if !self.is_running() {
            return false;
        }
        self.state = state;
        self.result = result;
        self.error = error;
        true
    }

    /// Handles one stream line; true when a listener should hear about a change.
    pub fn on_line(&mut self, line: &str) -> bool {
        if !self.is_running() {
            return false;
        }
        let mut changed = false;
        if !self.started && !line.trim().is_empty() {
            self.started = true;
            changed = true;
        }
        match parse_stream_line(line) {
            Some(StreamEvent::Progress { text })
                if self.progress.as_deref() != Some(text.as_str()) =>
            {
                self.progress = Some(text);
                changed = true;
            }
            Some(StreamEvent::Result(result)) => self.ended = Some(result),
            Some(StreamEvent::Init {
                conversation_id: Some(id),
            }) => self.conversation_id = Some(id),
            _ => {}
        }
        changed
    }

    /// Decides the end state once the process closed. True when this call ended the run.
    pub fn on_close(&mut self, code: Option<i32>, result_max_chars: usize) -> bool {
        if !self.is_running() {
            return false;
        }
        if let (Some(0), Some(ended)) = (code, self.ended.as_ref())
            && ended.status == "SUCCESS"
        {
            let response = ended.response.trim();
            return if response.is_empty() {
                let message = denied_message(&ended.denied_actions);
                self.end(RunState::Failed, None, Some(message))
            } else {
                let result = clip_text(response, result_max_chars);
                self.end(RunState::Finished, Some(result), None)
            };
        }
        let reason = match &self.ended {
            Some(ended) if ended.error.is_some() => ended.error.clone().unwrap_or_default(),
            Some(ended) if !ended.status.is_empty() && ended.status != "SUCCESS" => {
                format!("{ERROR_RESULT_MESSAGE} {}", ended.status)
            }
            _ => NO_RESULT_MESSAGE.to_owned(),
        };
        self.end(
            RunState::Failed,
            None,
            Some(clip_text(&reason, ERROR_MAX_CHARS)),
        )
    }

    /// The process could not start or broke: `not_found` names a missing program.
    pub fn on_spawn_error(&mut self, not_found: bool, detail: &str) -> bool {
        let message = if not_found { MISSING_MESSAGE } else { detail };
        self.end(
            RunState::Failed,
            None,
            Some(clip_text(message, ERROR_MAX_CHARS)),
        )
    }

    /// The run went past its time limit.
    pub fn on_timeout(&mut self) -> bool {
        self.end(RunState::Timeout, None, Some(TIMEOUT_MESSAGE.to_owned()))
    }

    /// The run was stopped on request; a run that already ended is left as it is.
    pub fn on_kill(&mut self) -> bool {
        self.end(RunState::Killed, None, None)
    }

    /// The process printed more than the output cap.
    pub fn on_output_overflow(&mut self) -> bool {
        self.end(
            RunState::Failed,
            None,
            Some(ERROR_RESULT_MESSAGE.to_owned()),
        )
    }
}
