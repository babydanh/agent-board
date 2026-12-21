//! A Claude Code run's own transcript read as the board's session log
//! (`server/src/company/claudeCode/claudeTranscriptLog.ts`): a work item that runs on
//! `claude -p` has no board log, so its `<config>/projects/<cwd>/<session id>.jsonl` is the log.
//!
//! Scope: per call (no state kept).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// `ENTRY_TEXT_CHARS`: wire ceiling for one entry's text.
const ENTRY_TEXT_CHARS: usize = 4000;
/// The tool input fields that name what a call was about, in Node's order.
const SUBJECT_KEYS: [&str; 7] = [
    "file_path",
    "command",
    "pattern",
    "skill",
    "url",
    "description",
    "path",
];

/// `claudeProjectsRoot`: `CLAUDE_CONFIG_DIR`, or `<home>/.claude`, then `projects`.
#[must_use]
pub fn claude_projects_root(home: &Path) -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map_or_else(|| home.join(".claude"), PathBuf::from)
        .join("projects")
}

/// `readClaudeTranscriptLog`: the newest `limit` text and tool entries of one run, oldest
/// first; a run whose transcript cannot be found or read has an empty log. `session_id` must
/// already be a safe log id.
#[must_use]
pub fn read_claude_transcript_log(session_id: &str, limit: usize, root: &Path) -> Vec<Value> {
    let Some(file) = find_transcript(root, session_id) else {
        return Vec::new();
    };
    let Ok(bytes) = std::fs::read(&file) else {
        return Vec::new();
    };
    let content = String::from_utf8_lossy(&bytes);
    let mut entries: Vec<Value> = Vec::new();
    for line in content.split('\n') {
        for mut entry in entries_of(line) {
            entry["seq"] = json!(entries.len() + 1);
            entries.push(entry);
        }
    }
    let skip = entries.len().saturating_sub(limit);
    entries.split_off(skip)
}

/// `findTranscript`: the first project folder holding `<session id>.jsonl`.
fn find_transcript(root: &Path, session_id: &str) -> Option<PathBuf> {
    let dirs = std::fs::read_dir(root).ok()?;
    dirs.filter_map(Result::ok)
        .filter(|dir| dir.file_type().is_ok_and(|t| t.is_dir()))
        .map(|dir| dir.path().join(format!("{session_id}.jsonl")))
        .find(|file| file.exists())
}

/// `clipText`: at most `max` code points once the UTF-16 length passes `max`.
fn clip_text(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
        return text.to_owned();
    }
    text.chars().take(max).collect()
}

/// `entriesOf`: the text and tool-use blocks of one assistant line.
fn entries_of(line: &str) -> Vec<Value> {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    if value["type"] != "assistant" {
        return Vec::new();
    }
    let Some(blocks) = value["message"]["content"].as_array() else {
        return Vec::new();
    };
    let at = value["timestamp"]
        .as_str()
        .unwrap_or("1970-01-01T00:00:00.000Z");
    let mut out = Vec::new();
    for block in blocks {
        let text = block["text"].as_str().map(str::trim);
        match (block["type"].as_str(), text, block["name"].as_str()) {
            (Some("text"), Some(text), _) if !text.is_empty() => out.push(json!({
                "at": at, "kind": "text", "runEpoch": 1, "text": clip_text(text, ENTRY_TEXT_CHARS),
            })),
            (Some("tool_use"), _, Some(name)) => out.push(json!({
                "at": at, "kind": "tool", "runEpoch": 1, "toolName": name,
                "text": clip_text(&tool_subject(&block["input"]), ENTRY_TEXT_CHARS),
            })),
            _ => {}
        }
    }
    out
}

/// `toolSubject`: the call's file, command, pattern or skill, or nothing.
fn tool_subject(input: &Value) -> String {
    SUBJECT_KEYS
        .iter()
        .filter_map(|key| input[*key].as_str().map(str::trim))
        .find(|field| !field.is_empty())
        .unwrap_or("")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-CLAUDE-LOG-01: assistant text and tool calls become entries, numbered before the
    /// newest `limit` are kept; other lines and a missing transcript read as nothing.
    #[test]
    fn a_claude_transcript_reads_as_the_session_log() {
        let root = std::env::temp_dir().join(format!("pa-claude-log-{}", std::process::id()));
        let dir = root.join("C--work");
        std::fs::create_dir_all(&dir).expect("dirs");
        let long = "x".repeat(ENTRY_TEXT_CHARS + 5);
        let lines = [
            json!({ "type": "user", "message": { "content": [{ "type": "text", "text": "hi" }] } }).to_string(),
            "not json".to_owned(),
            json!({ "type": "assistant", "timestamp": "2026-12-20T00:00:00.000Z", "message": { "content": [
                { "type": "text", "text": "  first  " },
                { "type": "text", "text": "   " },
                { "type": "tool_use", "name": "Read", "input": { "pattern": "p", "file_path": " a.rs " } },
            ] } }).to_string(),
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": long }] } }).to_string(),
        ];
        std::fs::write(dir.join("s-1.jsonl"), lines.join("\n")).expect("transcript");
        let entries = read_claude_transcript_log("s-1", 2, &root);
        assert_eq!(
            entries[0],
            json!({ "at": "2026-12-20T00:00:00.000Z", "kind": "tool", "runEpoch": 1, "toolName": "Read", "text": "a.rs", "seq": 2 })
        );
        assert_eq!(entries[1]["at"], "1970-01-01T00:00:00.000Z");
        assert_eq!(entries[1]["seq"], 3);
        assert_eq!(
            entries[1]["text"].as_str().map(|t| t.chars().count()),
            Some(ENTRY_TEXT_CHARS)
        );
        assert_eq!(entries.len(), 2);
        assert_eq!(
            read_claude_transcript_log("missing", 5, &root),
            Vec::<Value>::new()
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
