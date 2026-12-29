//! Whether a session on a machine ended its turn, read from the transcript Claude Code writes: a
//! session at rest that did not report done waits for somebody.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most of its last words that is kept.
const LAST_CHARS: usize = 200;
/// A session that wakes itself up is given this long after its time.
const WAKE_GRACE_MS: f64 = 120_000.0;
const NOTICE: &str = "<task-notification>";

/// Where the turn of a session stands, as far as its transcript was read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Turn {
    ended: bool,
    /// Commands and assistants it left running, by the id their notice names, each with when it
    /// ends by itself; 0 for one that may run for ever.
    running: BTreeMap<String, f64>,
    /// When it starts again by itself; 0 for never.
    wakes_at: f64,
    /// The end of what it said last.
    last: String,
}

impl Turn {
    /// Its last words, when its turn is over and nothing of it runs.
    pub(super) fn at_rest(&self, now: f64) -> Option<&str> {
        let mut runs = self.running.values();
        let runs = runs.any(|&until| until == 0.0 || now < until);
        let rests = self.ended && !runs && now >= self.wakes_at;
        rests.then_some(self.last.as_str())
    }

    /// Takes in one line of the transcript.
    pub(super) fn hear(&mut self, line: &str, now: f64) {
        let event: Value = serde_json::from_str(line).unwrap_or_default();
        // An assistant of its own writes here too; its turns are not the session's.
        if event["isSidechain"] == true {
            return;
        }
        match event["type"].as_str() {
            Some("assistant") => self.spoke(&event["message"]),
            Some("user") => self.told(&event, now),
            Some("queue-operation") => self.noticed(&event["content"]),
            Some("attachment") => self.attached(&event["attachment"]),
            _ => {}
        }
    }

    fn spoke(&mut self, message: &Value) {
        let why = message["stop_reason"].as_str();
        self.ended = why.is_some_and(|why| why != "tool_use" && why != "pause_turn");
        let said = words(&message["content"]);
        let said = said.trim();
        if said.is_empty() {
            return;
        }
        let over = said.chars().count().saturating_sub(LAST_CHARS);
        let cut = if over > 0 { "…" } else { "" };
        self.last = cut.chars().chain(said.chars().skip(over)).collect();
    }

    fn told(&mut self, event: &Value, now: f64) {
        self.started(&event["toolUseResult"], now);
        let content = &event["message"]["content"];
        self.noticed(content);
        let said = words(content);
        // Neither the summary of a compaction nor a command of the terminal starts a turn.
        let own = said.starts_with("<command-") || said.starts_with("<local-command-");
        if event["isCompactSummary"] == true || own {
            return;
        }
        self.ended = said.starts_with("[Request interrupted by user");
    }

    /// What a tool left running, or stopped, as Claude Code notes it beside the answer.
    fn started(&mut self, result: &Value, now: f64) {
        let id = |key: &str| result[key].as_str().map(str::to_owned);
        if let Some(stopped) = id("task_id") {
            self.running.remove(&stopped);
        }
        let launched = result["isAsync"] == true || result["status"] == "async_launched";
        let watches = result["persistent"] == true;
        let runs = id("backgroundTaskId")
            .or_else(|| id("resumedAgentId"))
            .or_else(|| id("agentId").filter(|_| launched))
            .or_else(|| id("taskId").filter(|_| launched || watches));
        self.running.extend(runs.map(|id| (id, 0.0)));
        if let Some(at) = result["scheduledFor"].as_f64() {
            self.wakes_at = at + WAKE_GRACE_MS;
        }
        // One that watches for a while ends by itself, with or without a notice.
        if let (false, Some(limit), Some(id)) =
            (watches, result["timeoutMs"].as_f64(), id("taskId"))
        {
            self.running
                .insert(id, (now + limit + WAKE_GRACE_MS).ceil());
        }
    }

    fn attached(&mut self, attachment: &Value) {
        let hook = attachment["hookName"].as_str().unwrap_or_default();
        if ["SessionStart:startup", "SessionStart:resume"].contains(&hook) {
            // A new program: what the one before it left running went with it.
            self.running.clear();
            self.wakes_at = 0.0;
        }
        if attachment["type"] == "queued_command" {
            self.noticed(&attachment["prompt"]);
        }
    }

    /// The notices of what ended. One without a status is only news of it.
    fn noticed(&mut self, content: &Value) {
        let text = words(content);
        for notice in text.split(NOTICE).skip(1) {
            let notice = notice.split("</task-notification>").next();
            let notice = notice.unwrap_or_default();
            let id = notice.split_once("<task-id>");
            let id = id.and_then(|(_, rest)| rest.split_once("</task-id>"));
            if let (Some((id, _)), true) = (id, notice.contains("<status>")) {
                self.running.remove(id.trim());
            }
        }
    }
}

/// The text of a message: whole, or in blocks. The answer of a tool is none.
fn words(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let blocks = content.as_array().into_iter().flatten();
    let texts = blocks.filter(|block| block["type"] == "text");
    let texts: Vec<&str> = texts.filter_map(|block| block["text"].as_str()).collect();
    texts.join("\n")
}
