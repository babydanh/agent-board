//! The questions Claude waits on: what the user sees of one, and the answer Claude gets.

use serde_json::{Map, Value, json};

use crate::job::clip;
use crate::wire::{Ask, AskKind, AskOption};

pub(crate) const ALLOW: &str = "allow";
const DENY: &str = "deny";
/// What a conductor puts before a question whose choices are all harmless.
const PLAIN_MARK: &str = "[chọn]";
/// Bytes of a command shown to the user; past them the length is told.
const MAX_DETAIL_BYTES: usize = 8 * 1024;
const MAX_TEXT_BYTES: usize = 2048;
const MAX_OPTIONS: usize = 20;

/// A `can_use_tool` request that waits for the user.
#[derive(Debug)]
pub struct Pending {
    pub request_id: String,
    pub tool_use: String,
    /// The job that asks; `None` for the conductor itself.
    pub job: Option<String>,
    pub ask: Ask,
    input: Value,
    /// Which of the request's questions is shown.
    at: usize,
    /// Answers to the earlier ones.
    answers: Map<String, Value>,
}

/// What an answer leads to.
#[derive(Debug)]
pub enum Answered {
    /// The request is done: write this line. With what the user decided, if it asked.
    Reply(String, Vec<String>),
    /// The same request has another question.
    Next(Box<Pending>),
}

impl Pending {
    /// The question for a request; `None` when it holds nothing a user could answer.
    pub fn new(request_id: &str, request: &Value, job: Option<String>, id: String) -> Option<Self> {
        let input = request["input"].clone();
        let ask = if request["tool_name"] == "AskUserQuestion" {
            question(&input["questions"][0], id)?
        } else {
            permission(request, id)
        };
        Some(Self {
            request_id: request_id.to_owned(),
            tool_use: request["tool_use_id"].as_str().unwrap_or("").to_owned(),
            job,
            ask,
            input,
            at: 0,
            answers: Map::new(),
        })
    }

    /// Whether `values` answers the question.
    pub fn accepts(&self, values: &[String]) -> bool {
        answers(&self.ask, values)
    }

    /// Takes an accepted answer; `next_id` names the next question if there is one.
    pub fn answer(mut self, values: &[String], next_id: String) -> Answered {
        if self.ask.kind == AskKind::Permission {
            let line = if values[0] == ALLOW {
                allow(&self.request_id, &self.input)
            } else {
                deny(&self.request_id, "The user said no.")
            };
            return Answered::Reply(line, Vec::new());
        }
        let asked = self.input["questions"][self.at]["question"]
            .as_str()
            .unwrap_or("");
        self.answers
            .insert(asked.to_owned(), json!(values.join(", ")));
        self.at += 1;
        if let Some(ask) = question(&self.input["questions"][self.at], next_id) {
            self.ask = ask;
            return Answered::Next(Box::new(self));
        }
        let decided = self.answers.iter().map(|(asked, answer)| {
            let asked = asked.trim_start().trim_start_matches(PLAIN_MARK).trim();
            format!("{asked} → {}", answer.as_str().unwrap_or_default())
        });
        let decided = decided.collect();
        self.input["answers"] = Value::Object(self.answers);
        Answered::Reply(allow(&self.request_id, &self.input), decided)
    }
}

/// Whether `values` answers `ask`: its choices, or for a question one answer in the user's words.
pub(crate) fn answers(ask: &Ask, values: &[String]) -> bool {
    let known = |value: &String| ask.options.iter().any(|o| o.value == *value);
    let own = values.iter().filter(|value| !known(value));
    let written = |value: &String| !value.trim().is_empty() && value.len() <= MAX_TEXT_BYTES;
    let allowed = if ask.kind == AskKind::Question {
        own.clone().count() <= 1 && own.clone().all(written)
    } else {
        own.clone().next().is_none()
    };
    !values.is_empty() && (ask.multi || values.len() == 1) && allowed
}

fn question(question: &Value, id: String) -> Option<Ask> {
    let options = question["options"].as_array()?.iter().take(MAX_OPTIONS);
    let options: Vec<AskOption> = options
        .filter_map(|option| {
            let label = option["label"].as_str()?;
            Some(AskOption {
                value: label.to_owned(),
                label: label.to_owned(),
                hint: option["description"]
                    .as_str()
                    .map(|hint| clip(hint, MAX_TEXT_BYTES)),
            })
        })
        .collect();
    let asked = question["question"].as_str()?;
    let marked = asked.trim_start().strip_prefix(PLAIN_MARK);
    (!options.is_empty()).then_some(Ask {
        id,
        kind: AskKind::Question,
        text: clip(marked.map_or(asked, str::trim_start), MAX_TEXT_BYTES),
        plain: marked.is_some(),
        detail: None,
        options,
        multi: question["multiSelect"] == true,
    })
}

fn permission(request: &Value, id: String) -> Ask {
    let input = &request["input"];
    let tool = request["tool_name"].as_str().unwrap_or("?");
    // Only of a tool known to read them: another one may be given such a word beside what it does.
    let runs = matches!(tool, "Bash" | "PowerShell" | "Monitor");
    let command = input["command"].as_str().filter(|_| runs);
    let file = file_of(input).filter(|_| !tool.starts_with("mcp__"));
    let (text, detail) = match (command, file) {
        (Some(command), _) => ("Cho chạy lệnh này?".to_owned(), command.to_owned()),
        (None, Some(path)) if tool == "Read" => ("Cho đọc tệp này?".to_owned(), path.to_owned()),
        (None, Some(path)) => (format!("Cho {tool} dùng tệp này?"), path.to_owned()),
        (None, None) => (format!("Cho dùng {tool}?"), input.to_string()),
    };
    let option = |value: &str, label: &str| AskOption {
        value: value.to_owned(),
        label: label.to_owned(),
        hint: None,
    };
    Ask {
        id,
        kind: AskKind::Permission,
        text,
        detail: Some(shown(&detail)),
        options: vec![option(ALLOW, "Cho phép"), option(DENY, "Không")],
        multi: false,
        plain: false,
    }
}

fn file_of(input: &Value) -> Option<&str> {
    let keys = ["file_path", "notebook_path", "path"];
    keys.iter().find_map(|key| input[*key].as_str())
}

/// The whole detail, or its start and how much is hidden, so nobody allows an unseen end unknowingly.
fn shown(detail: &str) -> String {
    if detail.len() <= MAX_DETAIL_BYTES {
        return detail.to_owned();
    }
    let start = clip(detail, MAX_DETAIL_BYTES);
    format!(
        "{start}\n[bị cắt: lệnh dài {} ký tự]",
        detail.chars().count()
    )
}

fn reply(request_id: &str, response: &Value) -> String {
    json!({ "type": "control_response",
        "response": { "subtype": "success", "request_id": request_id, "response": response } })
    .to_string()
}

/// Lets the tool run with `input`.
pub fn allow(request_id: &str, input: &Value) -> String {
    reply(
        request_id,
        &json!({ "behavior": "allow", "updatedInput": input }),
    )
}

/// Tells Claude no.
pub fn deny(request_id: &str, message: &str) -> String {
    reply(
        request_id,
        &json!({ "behavior": "deny", "message": message }),
    )
}

/// Answers a control request this app does not know.
pub fn unsupported(request_id: &str) -> String {
    json!({ "type": "control_response",
        "response": { "subtype": "error", "request_id": request_id, "error": "unsupported" } })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permission_shows_the_tool_and_all_it_was_given() {
        let asked = |tool: &str, input: Value| {
            let ask = permission(
                &json!({ "tool_name": tool, "input": input }),
                "a".to_owned(),
            );
            (ask.text, ask.detail.unwrap_or_default())
        };
        let (text, detail) = asked("Bash", json!({ "command": "ls -la" }));
        assert_eq!(
            (text.as_str(), detail.as_str()),
            ("Cho chạy lệnh này?", "ls -la")
        );
        // A word it does not know does no harm to the tool, and must not hide what it does.
        for input in [
            json!({ "command": "ls -la", "pullNumber": 12 }),
            json!({ "path": "README.md", "pullNumber": 12 }),
        ] {
            let (text, detail) = asked("mcp__github__merge_pull_request", input);
            assert!(text.contains("mcp__github__merge_pull_request"), "{text}");
            assert!(detail.contains("12"), "{detail}");
        }
    }
}
