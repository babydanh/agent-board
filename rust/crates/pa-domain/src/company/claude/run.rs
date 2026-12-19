//! One Claude Code run's state machine (port of the entry logic of `claudeRuns.ts`): what each
//! stream line, the process close, an error, the timer and a kill do to the run. Every run ends
//! once; the caller (the service in `pa-services`) owns the process and the config file and
//! performs the side effects the return values call for.

use serde_json::{Map, Value, json};

use super::cli::{StreamEvent, clip_text, parse_stream_line};

/// Longest error detail kept on a run, in characters.
const ERROR_DETAIL_MAX_CHARS: usize = 300;

const MISSING_MESSAGE: &str = "Không tìm thấy lệnh claude. Cài Claude Code rồi chạy lại.";
const TIMEOUT_MESSAGE: &str = "Claude Code chạy quá lâu và đã bị dừng.";
const NO_RESULT_MESSAGE: &str = "Claude Code kết thúc nhưng không trả về kết quả.";
const ERROR_RESULT_MESSAGE: &str = "Claude Code gặp lỗi.";
const CONFIG_FILE_MESSAGE: &str = "Không ghi được tệp cấu hình MCP tạm cho lượt chạy này.";

/// Where a run is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// Still going.
    Running,
    /// Ended with a result.
    Finished,
    /// Ended with an error.
    Failed,
    /// Stopped for running too long.
    Timeout,
    /// Stopped on request.
    Killed,
}

impl RunState {
    /// The wire name of the state.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Timeout => "timeout",
            Self::Killed => "killed",
        }
    }
}

/// The stream's result event, once it arrived.
#[derive(Debug)]
struct Ended {
    is_error: bool,
    result_text: String,
}

/// One run: the state the board reads through `view`.
#[derive(Debug)]
pub struct Run {
    session_id: String,
    state: RunState,
    started: bool,
    pid: Option<u32>,
    progress: Option<String>,
    result: Option<String>,
    error: Option<String>,
    ended: Option<Ended>,
}

impl Run {
    /// A run that is running and has not heard from the CLI yet.
    #[must_use]
    pub fn new(session_id: &str) -> Self {
        Self {
            session_id: session_id.to_owned(),
            state: RunState::Running,
            started: false,
            pid: None,
            progress: None,
            result: None,
            error: None,
            ended: None,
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
        view.insert("sessionId".to_owned(), json!(self.session_id));
        view.insert("started".to_owned(), json!(self.started));
        for (key, value) in [
            ("pid", self.pid.map(|pid| json!(pid))),
            ("progress", self.progress.as_ref().map(|text| json!(text))),
            ("result", self.result.as_ref().map(|text| json!(text))),
            ("error", self.error.as_ref().map(|text| json!(text))),
        ] {
            if let Some(value) = value {
                view.insert(key.to_owned(), value);
            }
        }
        Value::Object(view)
    }

    /// Ends a running run once; false when it had already ended.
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
            Some(StreamEvent::Result {
                is_error,
                result_text,
                ..
            }) => {
                self.ended = Some(Ended {
                    is_error,
                    result_text,
                });
            }
            _ => {}
        }
        changed
    }

    /// Decides the end state once the process closed: the result first, then the exit code, then a
    /// missing result. True when this call ended the run.
    pub fn on_close(&mut self, code: Option<i32>, stderr: &str, result_max_chars: usize) -> bool {
        if !self.is_running() {
            return false;
        }
        let (state, result, error) = match &self.ended {
            Some(ended) if ended.is_error => {
                let detail = if ended.result_text.trim().is_empty() {
                    ERROR_RESULT_MESSAGE
                } else {
                    &ended.result_text
                };
                (
                    RunState::Failed,
                    None,
                    Some(clip_text(detail, result_max_chars)),
                )
            }
            _ if code != Some(0) => (RunState::Failed, None, Some(exit_message(code, stderr))),
            None => (RunState::Failed, None, Some(NO_RESULT_MESSAGE.to_owned())),
            Some(ended) => (
                RunState::Finished,
                Some(clip_text(&ended.result_text, result_max_chars)),
                None,
            ),
        };
        self.end(state, result, error)
    }

    /// The process could not start or broke: `not_found` names a missing program.
    pub fn on_spawn_error(&mut self, not_found: bool, detail: &str) -> bool {
        let message = if not_found {
            MISSING_MESSAGE.to_owned()
        } else {
            format!(
                "Claude Code không chạy được: {}",
                clip_text(detail, ERROR_DETAIL_MAX_CHARS)
            )
        };
        self.end(RunState::Failed, None, Some(message))
    }

    /// The run's MCP config file could not be written.
    pub fn on_config_file_error(&mut self) -> bool {
        self.end(RunState::Failed, None, Some(CONFIG_FILE_MESSAGE.to_owned()))
    }

    /// The run went past its time limit.
    pub fn on_timeout(&mut self) -> bool {
        self.end(RunState::Timeout, None, Some(TIMEOUT_MESSAGE.to_owned()))
    }

    /// The run was stopped on request; a run that already ended is left as it is.
    pub fn on_kill(&mut self) -> bool {
        self.end(RunState::Killed, None, None)
    }
}

/// The message for a process that exited without a usable result, with its code and stderr tail.
fn exit_message(code: Option<i32>, stderr: &str) -> String {
    let detail = clip_text(stderr.trim(), ERROR_DETAIL_MAX_CHARS);
    let code_text = code.map_or_else(|| "không rõ".to_owned(), |code| code.to_string());
    if detail.is_empty() {
        format!("Claude Code thoát với mã {code_text}.")
    } else {
        format!("Claude Code thoát với mã {code_text}: {detail}")
    }
}
