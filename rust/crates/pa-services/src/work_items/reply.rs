//! The last reply of an agent, read from its own transcript (port of `herdr/agentReply.ts`): the
//! whole final report, where a pane's screen holds only its last lines. Never fails: an unknown or
//! unreadable transcript reads as none.

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The part of a transcript read from its end: a final report lies within it.
const TAIL_BYTES: u64 = 1024 * 1024;

/// The text of an assistant message, from either transcript format; empty when it has none.
pub(super) fn assistant_text(line: &str) -> String {
    if !line.contains("\"assistant\"") {
        return String::new();
    }
    let Ok(entry) = serde_json::from_str::<Value>(line) else {
        return String::new();
    };
    let message = &entry["message"];
    if message["role"] != "assistant" {
        return String::new();
    }
    let Some(parts) = message["content"].as_array() else {
        return String::new();
    };
    parts
        .iter()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// The last assistant text in a transcript's tail.
pub(super) fn last_assistant_text(file: &Path) -> Option<String> {
    let mut handle = std::fs::File::open(file).ok()?;
    let size = handle.metadata().ok()?.len();
    let start = size.saturating_sub(TAIL_BYTES);
    handle.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    handle.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.split('\n').collect();
    // A tail that starts mid-file starts mid-line: that first piece is not a whole entry.
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    lines
        .iter()
        .rev()
        .map(|line| assistant_text(line))
        .find(|text| !text.is_empty())
}

fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// Claude Code keeps a session under the project folder named after its cwd: look in each.
fn claude_transcript(session_id: &str, projects_dir: &Path) -> Option<PathBuf> {
    if !is_uuid(session_id) {
        return None;
    }
    std::fs::read_dir(projects_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path().join(format!("{session_id}.jsonl")))
        .find(|file| file.is_file())
}

/// The agent's last reply: its transcript file when it named one, else a Claude Code session's.
pub(super) fn last_agent_reply(
    kind: &str,
    session_file: Option<&str>,
    session_id: Option<&str>,
    claude_projects_dir: &Path,
) -> Option<String> {
    let file = match (session_file, session_id) {
        (Some(file), _) => Some(PathBuf::from(file)),
        (None, Some(id)) if kind == "claude" => claude_transcript(id, claude_projects_dir),
        _ => None,
    }?;
    last_assistant_text(&file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistant_text_should_join_the_text_parts_of_an_assistant_message() {
        let line = r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":" A "},{"type":"tool_use"},{"type":"text","text":"B"}]}}"#;
        assert_eq!(assistant_text(line), "A \nB");
    }

    #[test]
    fn last_assistant_text_should_read_the_newest_reply() {
        let dir = std::env::temp_dir().join(format!("pa-wi-reply-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.jsonl");
        let line = |text: &str| {
            format!(
                r#"{{"message":{{"role":"assistant","content":[{{"type":"text","text":"{text}"}}]}}}}"#
            )
        };
        std::fs::write(&file, format!("{}\n{}\n{{}}\n", line("cũ"), line("mới"))).unwrap();
        let reply = last_assistant_text(&file);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(reply.as_deref(), Some("mới"));
    }
}
