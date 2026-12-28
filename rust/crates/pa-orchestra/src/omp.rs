//! An omp conductor speaks omp's RPC frames; the state machine speaks Claude Code's stream-json.
//! This translates between the two, so one state machine serves both.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::permission;

/// The `startup_failure_reason` of an omp that did not load the gate.
pub const NO_GATE: &str = "no_gate";
const NO_GATE_TEXT: &str = "Không nạp được phần hỏi quyền của omp nên chưa gửi gì";
const YES: &str = "Cho phép";
const NO: &str = "Không";

/// The extension omp loads: it asks the app about every tool call, subagents included.
pub const GATE: &str = include_str!("gate.js");

/// Settings laid over the user's for the gate: omp otherwise refuses a call after 30 s, long
/// before somebody who is away from the screen can answer.
pub const GATE_SETTINGS: &str = "extensionHandlers:\n  toolCallTimeoutMs: 86400000\n";

/// What one frame of omp means.
#[derive(Debug, Default, PartialEq)]
pub struct Turned {
    /// Lines of the stream the state machine reads.
    pub events: Vec<Value>,
    /// Frames to write back to omp.
    pub replies: Vec<String>,
}

/// What an open dialog of omp expects back.
#[derive(Debug)]
enum Dialog {
    Gate,
    Confirm(String),
    Select(String),
    /// The ask tool: the id, text and labels of each question.
    Ask(Vec<Asked>),
}

#[derive(Debug)]
struct Asked {
    id: Value,
    text: String,
    labels: Vec<String>,
}

#[derive(Debug, Default)]
enum Gate {
    #[default]
    Awaited,
    There,
    Missing,
}

/// The state of one omp process.
#[derive(Debug, Default)]
pub struct Translator {
    gate: Gate,
    /// Lines that wait for the gate: without it no prompt may reach omp.
    held: Vec<String>,
    dialogs: HashMap<String, Dialog>,
    /// The title of each subagent a `task` call names.
    titles: HashMap<String, String>,
    /// The session omp has no file for yet: it writes one when the model first answers.
    unsaved: Option<Value>,
    running: bool,
    /// Messages of the user written since the last turn began.
    sent: u64,
    /// Those this turn began with, until the model first answers it.
    unanswered: Option<u64>,
}

impl Translator {
    /// What to write as soon as the process runs.
    #[must_use]
    pub fn start() -> Vec<String> {
        [
            json!({ "type": "set_subagent_subscription", "level": "events" }),
            json!({ "type": "set_ask_dialog", "enabled": true }),
            json!({ "type": "get_state" }),
        ]
        .iter()
        .map(Value::to_string)
        .collect()
    }

    /// A line of the state machine as omp's; `None` when there is nothing to write now.
    pub fn turn_out(&mut self, line: String) -> Option<String> {
        match self.gate {
            Gate::Awaited => {
                self.held.push(line);
                None
            }
            Gate::Missing => None,
            Gate::There => self.translate(&line),
        }
    }

    fn translate(&mut self, line: &str) -> Option<String> {
        let line: Value = serde_json::from_str(line).ok()?;
        if line["type"] == "user" {
            self.sent += 1;
            let message = &line["message"]["content"];
            let prompt =
                json!({ "type": "prompt", "message": message, "streamingBehavior": "followUp" });
            return Some(prompt.to_string());
        }
        if line["request"]["subtype"] == "stop_task" {
            let cancel = json!({ "type": "cancel_subagent", "id": line["request_id"],
                "subagentId": line["request"]["task_id"] });
            return Some(cancel.to_string());
        }
        let response = &line["response"];
        let id = response["request_id"].as_str()?;
        let dialog = self.dialogs.remove(id)?;
        let answer = &response["response"];
        let allowed = answer["behavior"] == "allow";
        let answers = &answer["updatedInput"]["answers"];
        let mut frame = json!({ "type": "extension_ui_response", "id": id });
        let (key, value) = match dialog {
            Dialog::Gate => ("confirmed", json!(allowed)),
            _ if !allowed => ("cancelled", json!(true)),
            Dialog::Confirm(asked) => ("confirmed", json!(answers[asked] == YES)),
            Dialog::Select(asked) => ("value", answers[asked].clone()),
            Dialog::Ask(asked) => {
                let chosen = asked.iter().map(|question| chosen(question, answers));
                ("answers", chosen.collect())
            }
        };
        frame[key] = value;
        Some(frame.to_string())
    }

    /// Reads one line of omp's output.
    pub fn turn_in(&mut self, frame: &[u8]) -> Turned {
        let mut turned = Turned::default();
        let Ok(frame) = serde_json::from_slice::<Value>(frame) else {
            return turned;
        };
        match frame["type"].as_str() {
            Some("extension_ui_request") => self.on_dialog(&frame, &mut turned),
            Some("response") if frame["command"] == "get_state" => {
                self.on_state(&frame["data"], &mut turned);
            }
            Some("response") if frame["command"] == "cancel_subagent" => {
                if frame["success"] == false || frame["data"]["cancelled"] == false {
                    turned.events.push(json!({ "type": "control_response",
                        "response": { "subtype": "error", "request_id": frame["id"] } }));
                }
            }
            Some("subagent_lifecycle") => self.on_subagent(&frame["payload"], &mut turned),
            Some("subagent_event") => {
                let id = frame["payload"]["id"].clone();
                on_message(&frame["payload"]["event"], &id, &mut turned);
            }
            Some("message_end") => {
                if frame["message"]["role"] == "assistant" {
                    // Its first answer says that the message is there, as Claude Code's start does.
                    let read = self.unanswered.take();
                    let session = self.unsaved.take();
                    if read.is_some() || session.is_some() {
                        let session = session.unwrap_or_default();
                        turned.events.push(init(&session, read.unwrap_or(0)));
                    }
                }
                on_message(&frame, &Value::Null, &mut turned);
            }
            Some("tool_execution_start") if frame["toolName"] == "task" => {
                self.remember_titles(&frame["args"]);
            }
            Some("agent_start") => {
                self.running = true;
                self.unanswered = Some(std::mem::take(&mut self.sent));
            }
            // Not the end while omp has more to do by itself: a retry, a compaction, a job's news.
            Some("agent_end") if frame["isTerminal"] != false => {
                self.running = false;
                turned.events.push(result(None));
            }
            Some("prompt_result") if frame["status"] == "error" => {
                let message = frame["error"]["message"].as_str().unwrap_or("omp");
                turned.events.push(result(Some(message)));
            }
            Some("response") if frame["command"] == "prompt" && frame["success"] == false => {
                let message = frame["error"].as_str().unwrap_or("omp");
                turned.events.push(result(Some(message)));
            }
            // A command omp answered itself: no turn will follow.
            Some("response") if frame["command"] == "prompt" => {
                self.answered(&frame["data"], &mut turned);
            }
            Some("prompt_result") => self.answered(&frame, &mut turned),
            Some("command_output") => {
                let text = json!({ "type": "text", "text": frame["text"] });
                turned
                    .events
                    .push(json!({ "type": "assistant", "parent_tool_use_id": null,
                    "message": { "content": [text] } }));
            }
            _ => {}
        }
        turned
    }

    fn answered(&self, data: &Value, turned: &mut Turned) {
        if data["agentInvoked"] == false && !self.running {
            turned.events.push(result(None));
        }
    }

    fn on_state(&mut self, data: &Value, turned: &mut Turned) {
        self.unsaved = Some(data["sessionId"].clone());
        turned.events.push(init(&Value::Null, 0));
        // The gate reports before omp answers anything, so by now it never will.
        if matches!(self.gate, Gate::Awaited) {
            self.gate = Gate::Missing;
            self.held.clear();
            let mut failed = result(Some(NO_GATE_TEXT));
            failed["startup_failure_reason"] = json!(NO_GATE);
            turned.events.push(failed);
        }
    }

    fn on_dialog(&mut self, frame: &Value, turned: &mut Turned) {
        let Some(id) = frame["id"].as_str() else {
            return;
        };
        let title = frame["title"].as_str().unwrap_or("omp").to_owned();
        match frame["method"].as_str() {
            Some("notify") if frame["message"] == "orchestra:ready" => {
                self.gate = Gate::There;
                for line in std::mem::take(&mut self.held) {
                    turned.replies.extend(self.translate(&line));
                }
            }
            Some("confirm") if title == "orchestra:gate" => {
                let call = frame["message"].as_str().unwrap_or("");
                let Ok(call) = serde_json::from_str::<Value>(call) else {
                    return turned.replies.push(cancel(id));
                };
                let tool = call["tool"].as_str().unwrap_or("");
                let (name, input) = as_claude(tool, &call["input"]);
                self.dialogs.insert(id.to_owned(), Dialog::Gate);
                let mut request = json!({ "subtype": "can_use_tool", "tool_name": name,
                    "input": input, "tool_use_id": call["id"] });
                if !runs_unasked(tool, &call["input"]) {
                    request["always_ask"] = json!(true);
                }
                if !call["agent"].is_null() {
                    request["agent_id"] = call["agent"].clone();
                }
                turned.events.push(
                    json!({ "type": "control_request", "request_id": id, "request": request }),
                );
            }
            Some("confirm") => {
                let options = json!([{ "label": YES }, { "label": NO }]);
                let asked = json!([{ "question": title, "options": options }]);
                self.dialogs.insert(id.to_owned(), Dialog::Confirm(title));
                turned.events.push(question(id, &asked));
            }
            Some("select") => {
                let options: Vec<Value> = list(&frame["options"])
                    .map(|option| json!({ "label": option.as_str().or(option["label"].as_str()) }))
                    .collect();
                let asked = json!([{ "question": title, "options": options }]);
                self.dialogs.insert(id.to_owned(), Dialog::Select(title));
                turned.events.push(question(id, &asked));
            }
            Some("ask") => self.on_ask(id, &frame["questions"], turned),
            Some("input" | "editor") => turned.replies.push(cancel(id)),
            Some("cancel") => {
                let gone = frame["targetId"].clone();
                self.dialogs.remove(gone.as_str().unwrap_or(""));
                turned
                    .events
                    .push(json!({ "type": "control_cancel_request", "request_id": gone }));
            }
            _ => {}
        }
    }

    fn on_ask(&mut self, id: &str, questions: &Value, turned: &mut Turned) {
        let asked = list(questions).map(|question| Asked {
            id: question["id"].clone(),
            text: question["question"].as_str().unwrap_or("").to_owned(),
            labels: list(&question["options"])
                .filter_map(|option| option["label"].as_str().map(str::to_owned))
                .collect(),
        });
        self.dialogs
            .insert(id.to_owned(), Dialog::Ask(asked.collect()));
        let shown: Vec<Value> = list(questions)
            .map(|q| json!({ "question": q["question"], "header": q["header"], "multiSelect": q["multi"] == true, "options": q["options"] }))
            .collect();
        turned.events.push(question(id, &Value::Array(shown)));
    }

    fn remember_titles(&mut self, args: &Value) {
        let tasks = list(&args["tasks"]).chain(std::iter::once(args));
        for task in tasks {
            if let (Some(name), Some(title)) = (task["name"].as_str(), task["description"].as_str())
            {
                self.titles.insert(name.to_owned(), title.to_owned());
            }
        }
    }

    fn on_subagent(&mut self, payload: &Value, turned: &mut Turned) {
        let Some(id) = payload["id"].as_str() else {
            return;
        };
        let status = match payload["status"].as_str() {
            Some("started") => {
                let title = payload["description"].as_str();
                let title = title.or(self.titles.get(id).map(String::as_str));
                turned
                    .events
                    .push(json!({ "type": "system", "subtype": "task_started",
                    "task_id": id, "tool_use_id": id, "description": title.unwrap_or(id),
                    "subagent_type": payload["agent"].as_str().unwrap_or("task"),
                    "is_backgrounded": payload["detached"] != false }));
                return;
            }
            Some("completed") => "completed",
            Some("aborted") => "stopped",
            _ => "failed",
        };
        turned
            .events
            .push(json!({ "type": "system", "subtype": "task_notification",
            "task_id": id, "tool_use_id": id, "status": status }));
    }
}

/// A finished message of the main session (`parent` null) or of a subagent.
fn on_message(frame: &Value, parent: &Value, turned: &mut Turned) {
    if frame["type"] != "message_end" {
        return;
    }
    let message = &frame["message"];
    let (kind, content) = match message["role"].as_str() {
        Some("assistant") => {
            let blocks = list(&message["content"]).filter_map(|block| match block["type"].as_str() {
                Some("text") => Some(json!({ "type": "text", "text": block["text"] })),
                Some("toolCall") => {
                    let name = block["name"].as_str().unwrap_or("");
                    let (name, input) = as_claude(name, &block["arguments"]);
                    Some(json!({ "type": "tool_use", "id": block["id"], "name": name, "input": input }))
                }
                _ => None,
            });
            ("assistant", blocks.collect::<Vec<Value>>())
        }
        Some("toolResult") => (
            "user",
            vec![
                json!({ "type": "tool_result", "tool_use_id": message["toolCallId"],
                "content": message["content"], "is_error": message["isError"] }),
            ],
        ),
        _ => return,
    };
    let mut event =
        json!({ "type": kind, "parent_tool_use_id": parent, "message": { "content": content } });
    // Answered before it has run, in Claude Code's words.
    if message["details"]["async"]["state"] == "running" {
        let job = &message["details"]["async"]["jobId"];
        event["tool_use_result"] = json!({ "backgroundTaskId": job });
    }
    turned.events.push(event);
}

/// `heard`: how many of the user's messages it has now.
fn init(session: &Value, heard: u64) -> Value {
    json!({ "type": "system", "subtype": "init", "session_id": session, "heard": heard })
}

/// Tools that only read, edit files or keep the conductor's own notes. Commands are judged by
/// the command rules; anything else, a tool of a later omp included, asks.
const UNASKED: [&str; 22] = [
    "read",
    "grep",
    "glob",
    "find",
    "write",
    "edit",
    "ast_grep",
    "ast_edit",
    "todo",
    "task",
    "think",
    "recall",
    "reflect",
    "retain",
    "wait",
    "yield",
    "checkpoint",
    "rewind",
    "context_notes",
    "new_context",
    "goal",
    "web_search",
];

fn runs_unasked(tool: &str, input: &Value) -> bool {
    match tool {
        "bash" => true,
        "lsp" => input["action"] != "request",
        "github" => input["op"].as_str().is_some_and(|op| {
            op.starts_with("search_") || matches!(op, "repo_view" | "file_read" | "run_watch")
        }),
        // omp writes through addresses too: into a running shell, or to run a tool.
        "write" | "edit" | "ast_edit" => {
            !texts(input).any(|text| text.contains("://") && !text.starts_with("local://"))
        }
        _ => tool.starts_with("mcp__") || UNASKED.contains(&tool),
    }
}

/// The paths a call names.
fn texts(input: &Value) -> impl Iterator<Item = &str> {
    let one = std::iter::once(&input["path"]).chain(list(&input["paths"]));
    let renamed = list(&input["edits"]).map(|edit| &edit["rename"]);
    one.chain(renamed).filter_map(Value::as_str)
}

/// A tool call in Claude Code's words, so one set of rules reads both. What names a secret file
/// is put where the rules look.
fn as_claude(tool: &str, input: &Value) -> (String, Value) {
    let mut input = input.clone();
    if matches!(tool, "bash" | "eval" | "ssh") {
        // What `eval` runs is its code, whatever else the model sends with it.
        if tool == "eval" && input.is_object() {
            input["command"] = input["code"].clone();
        }
        let name = match tool {
            "eval" => permission::CODE_TOOL,
            "ssh" => permission::REMOTE_TOOL,
            _ => "Bash",
        };
        return (name.to_owned(), input);
    }
    let secret = texts(&input)
        .chain(input["input"].as_str())
        // omp takes several paths in one text.
        .flat_map(|text| text.split(|c: char| c.is_whitespace() || "[]#\"';,{}".contains(c)))
        .find(|word| permission::names_secret(word))
        .map(str::to_owned);
    if let (Some(secret), Some(input)) = (secret, input.as_object_mut()) {
        input.insert("file_path".to_owned(), Value::String(secret));
    }
    let mut name = tool.to_owned();
    // Claude Code's names start with a capital.
    if !tool.starts_with("mcp__")
        && let Some(first) = name.get_mut(0..1)
    {
        first.make_ascii_uppercase();
    }
    (name, input)
}

fn chosen(question: &Asked, answers: &Value) -> Value {
    let answer = answers[&question.text].as_str().unwrap_or("");
    let is_label = |word: &str| question.labels.iter().any(|label| label == word);
    let selected: Vec<&str> = if is_label(answer) {
        vec![answer]
    } else if answer.split(", ").all(is_label) {
        answer.split(", ").collect()
    } else {
        Vec::new()
    };
    let mut chosen = json!({ "id": question.id, "selectedOptions": selected });
    if selected.is_empty() {
        chosen["customInput"] = json!(answer);
    }
    chosen
}

fn question(id: &str, questions: &Value) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": { "subtype": "can_use_tool",
        "tool_name": "AskUserQuestion", "input": { "questions": questions },
        "tool_use_id": id, "requires_user_interaction": true } })
}

fn result(error: Option<&str>) -> Value {
    json!({ "type": "result", "subtype": if error.is_some() { "error" } else { "success" },
        "is_error": error.is_some(), "result": error.unwrap_or("") })
}

fn cancel(id: &str) -> String {
    json!({ "type": "extension_ui_response", "id": id, "cancelled": true }).to_string()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

#[cfg(test)]
#[path = "omp_tests.rs"]
mod tests;
