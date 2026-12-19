//! The omp print-mode turn of the squad leader and judge (port of `squadRunner.ts`): its argv, the
//! final answer read from its JSON lines, the live progress reader and the process error text.

use std::fmt;

use serde_json::Value;

use crate::company::claude::cli::clip_text;

/// A turn failure whose message is shown to the user as it is (Node's `SquadLeaderError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaderError(pub String);

impl fmt::Display for LeaderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for LeaderError {}

/// The last characters of the answer a live update carries.
const LIVE_TEXT_CHARS: usize = 1500;
/// At most one live update per this many milliseconds.
const LIVE_INTERVAL_MS: i64 = 1000;
/// Longest detail of a turn error, in characters.
const DETAIL_MAX_CHARS: usize = 300;

/// The argument list for one print-mode turn.
#[must_use]
pub fn leader_args(
    command_args: &[String],
    model: &str,
    thinking: Option<&str>,
    prompt_path: &str,
) -> Vec<String> {
    let mut args: Vec<String> = command_args.to_vec();
    args.extend(
        [
            "-p",
            "--no-session",
            "--no-tools",
            "--no-extensions",
            "--no-skills",
            "--no-rules",
            "--no-title",
            "--mode",
            "json",
            "--model",
        ]
        .iter()
        .map(|item| (*item).to_owned()),
    );
    args.push(model.to_owned());
    if let Some(level) = thinking {
        args.push("--thinking".to_owned());
        args.push(level.to_owned());
    }
    args.push(format!("@{prompt_path}"));
    args
}

/// Reads the final text from omp's JSON-lines output: the last `agent_end` event carries the whole
/// conversation and the last assistant message holds the answer.
///
/// # Errors
/// The user-facing error, named by `who`, when omp reports a failure or the answer is empty.
pub fn leader_text_from_output(stdout: &str, who: &str) -> Result<String, LeaderError> {
    let no_answer = || LeaderError(format!("{who} không trả lời. Thử lại."));
    let mut messages: Option<Vec<Value>> = None;
    for line in stdout
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('{'))
    {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if event.get("type").and_then(Value::as_str) == Some("agent_end")
            && let Some(found) = event.get("messages").and_then(Value::as_array)
        {
            messages = Some(found.clone());
        }
    }
    let messages = messages.ok_or_else(no_answer)?;
    let assistant = messages
        .iter()
        .rev()
        .find(|message| message.get("role").and_then(Value::as_str) == Some("assistant"))
        .ok_or_else(no_answer)?;
    if matches!(
        assistant.get("stopReason").and_then(Value::as_str),
        Some("error" | "aborted")
    ) {
        let detail = assistant
            .get("errorMessage")
            .and_then(Value::as_str)
            .map_or_else(String::new, |text| clip_text(text, DETAIL_MAX_CHARS));
        return Err(LeaderError(if detail.is_empty() {
            format!("{who} gặp lỗi. Thử lại.")
        } else {
            format!("{who} gặp lỗi: {detail}. Thử lại.")
        }));
    }
    let text: String = assistant
        .get("content")
        .and_then(Value::as_array)
        .map_or_else(String::new, |parts| {
            parts
                .iter()
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect()
        });
    let text = text.trim();
    if text.is_empty() {
        return Err(LeaderError(format!("{who} trả về rỗng. Thử lại.")));
    }
    Ok(text.to_owned())
}

/// The error of a turn whose process failed: stopped by the user, killed on its timeout, or could
/// not run (the stderr, else `message`).
#[must_use]
pub fn process_error(
    killed: bool,
    aborted: bool,
    stderr: &str,
    message: &str,
    who: &str,
) -> LeaderError {
    if aborted {
        return LeaderError(format!("{who} đã dừng."));
    }
    if killed {
        return LeaderError(format!("{who} trả lời quá lâu (hơn 4 phút). Thử lại."));
    }
    let stderr = stderr.trim();
    let detail = if stderr.is_empty() { message } else { stderr };
    LeaderError(format!(
        "{who} không chạy được: {}",
        clip_text(detail, DETAIL_MAX_CHARS)
    ))
}

/// Where a running turn is: reasoning is counted, never shown; the answer's tail is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Only reasoning so far.
    Thinking,
    /// The answer is being written.
    Writing,
}

/// What a running turn has produced so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// Thinking or writing.
    pub phase: Phase,
    /// Characters of reasoning or of the answer, in UTF-16 units as Node counts them.
    pub chars: usize,
    /// The answer's tail while writing.
    pub text: Option<String>,
}

/// Reads omp's JSON-lines stdout as it arrives and reports the turn's progress: `thinking_delta`
/// events are counted, `text_delta` events build the answer; updates are spaced one second apart.
#[derive(Debug)]
pub struct LiveReader {
    carry: String,
    thinking: usize,
    text: String,
    last: Option<i64>,
}

impl Default for LiveReader {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveReader {
    /// A reader that has seen nothing.
    #[must_use]
    pub fn new() -> Self {
        Self {
            carry: String::new(),
            thinking: 0,
            text: String::new(),
            last: None,
        }
    }

    /// Reads one stdout chunk at `now_ms`; an update when something changed and one second passed.
    pub fn on_chunk(&mut self, chunk: &str, now_ms: i64) -> Option<Live> {
        let data = format!("{}{chunk}", self.carry);
        let mut parts: Vec<&str> = data.split('\n').collect();
        parts.pop().unwrap_or_default().clone_into(&mut self.carry);
        let mut changed = false;
        for line in parts {
            if !line.contains("\"message_update\"") {
                continue;
            }
            let Ok(event) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(update) = event.get("assistantMessageEvent") else {
                continue;
            };
            let Some(delta) = update.get("delta").and_then(Value::as_str) else {
                continue;
            };
            match update.get("type").and_then(Value::as_str) {
                Some("thinking_delta") => self.thinking += delta.encode_utf16().count(),
                Some("text_delta") => self.text.push_str(delta),
                _ => continue,
            }
            changed = true;
        }
        if !changed
            || self
                .last
                .is_some_and(|last| now_ms - last < LIVE_INTERVAL_MS)
        {
            return None;
        }
        self.last = Some(now_ms);
        if self.text.is_empty() {
            return Some(Live {
                phase: Phase::Thinking,
                chars: self.thinking,
                text: None,
            });
        }
        let total = self.text.chars().count();
        let tail: String = self
            .text
            .chars()
            .skip(total.saturating_sub(LIVE_TEXT_CHARS))
            .collect();
        Some(Live {
            phase: Phase::Writing,
            chars: self.text.encode_utf16().count(),
            text: Some(tail),
        })
    }
}
