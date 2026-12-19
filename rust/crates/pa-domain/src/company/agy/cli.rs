//! Pure Antigravity CLI argv and stream-json parsing for work-item runs (port of
//! `server/src/company/agyCode/agyCli.ts`).

use serde_json::Value;

use crate::company::claude::cli::clip_text;

/// The program name, spawned without a shell and found on PATH.
pub const COMMAND: &str = "agy";

/// The longest a run may go before its process tree is stopped: 30 minutes.
pub const RUN_TIMEOUT_MS: u64 = 30 * 60_000;

const PROGRESS_MAX_CHARS: usize = 300;

/// The argv of a worker run. The prompt goes through stdin (`--input-format text`), so there is no
/// `-p`: agy's `-p` takes the next argument as the prompt. A follow-up continues the conversation.
#[must_use]
pub fn worker_args(timeout_ms: u64, conversation_id: Option<&str>) -> Vec<String> {
    let timeout = if timeout_ms == RUN_TIMEOUT_MS {
        "30m".to_owned()
    } else {
        format!("{}s", timeout_ms.div_ceil(1000))
    };
    let mut args: Vec<String> = [
        "--output-format",
        "stream-json",
        "--input-format",
        "text",
        "--print-timeout",
    ]
    .iter()
    .map(|item| (*item).to_owned())
    .collect();
    args.push(timeout);
    if let Some(conversation) = conversation_id {
        args.push("--conversation".to_owned());
        args.push(conversation.to_owned());
    }
    args
}

/// A tool headless agy refused because its permission rules did not allow it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeniedAction {
    /// The permission kind, as a settings rule names it (`command`, `write`, ...).
    pub action: String,
    /// What the tool is called to the user.
    pub display_name: String,
}

/// The result line of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultEvent {
    /// `SUCCESS` or another status.
    pub status: String,
    /// The final answer.
    pub response: String,
    /// The error text, when the result carries one.
    pub error: Option<String>,
    /// What agy refused.
    pub denied_actions: Vec<DeniedAction>,
}

/// One event read from a stream-json line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// The conversation opened.
    Init {
        /// The conversation id, when the line names one.
        conversation_id: Option<String>,
    },
    /// A step's progress text.
    Progress {
        /// The progress line, at most 300 characters.
        text: String,
    },
    /// The run's result.
    Result(ResultEvent),
}

/// Reads one Antigravity stream-json record. Unknown and malformed lines read as nothing.
#[must_use]
pub fn parse_stream_line(line: &str) -> Option<StreamEvent> {
    let Value::Object(record) = serde_json::from_str::<Value>(line.trim()).ok()? else {
        return None;
    };
    let text_of =
        |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let root = Value::Object(record);
    match root.get("event").and_then(Value::as_str)? {
        "init" => {
            // agy 1.x puts conversation_id beside `init`, not in it; both are read.
            let conversation_id = text_of(&root, "conversation_id").or_else(|| {
                root.get("init")
                    .and_then(|init| text_of(init, "conversation_id"))
            });
            Some(StreamEvent::Init { conversation_id })
        }
        "step_update" => {
            let update = root
                .get("step_update")
                .filter(|update| update.is_object())?;
            let delta = text_of(update, "text_delta").unwrap_or_default();
            let step = text_of(update, "step_type").unwrap_or_default();
            let (delta, step) = (delta.trim(), step.trim());
            let text = match (step.is_empty(), delta.is_empty()) {
                (true, true) => return None,
                (true, false) => delta.to_owned(),
                (false, true) => step.to_owned(),
                (false, false) => format!("{step}: {delta}"),
            };
            Some(StreamEvent::Progress {
                text: clip_text(&text, PROGRESS_MAX_CHARS),
            })
        }
        "result" => {
            let result = root.get("result").filter(|result| result.is_object())?;
            let denied_actions = result
                .get("denied_actions")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |entries| {
                    entries.iter().filter_map(denied_action).collect()
                });
            Some(StreamEvent::Result(ResultEvent {
                status: text_of(result, "status").unwrap_or_default(),
                response: text_of(result, "response").unwrap_or_default(),
                error: text_of(result, "error"),
                denied_actions,
            }))
        }
        _ => None,
    }
}

fn denied_action(entry: &Value) -> Option<DeniedAction> {
    let action = entry.get("action")?.as_str()?.to_owned();
    let display_name = entry
        .get("display_name")
        .and_then(Value::as_str)
        .map_or_else(|| action.clone(), str::to_owned);
    Some(DeniedAction {
        action,
        display_name,
    })
}
