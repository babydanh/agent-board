//! omp's `<home>/.omp/agent/sessions/<folder>/<time>_<id>.jsonl`.

use std::path::Path;

use pa_domain::company::pool::parse_iso_millis;
use pa_orchestra::contract::{PastKind, PastLine};
use serde_json::Value;

use super::claude::{Session, title};
use super::files::{self, Found};

/// Keeps omp's ids apart from Claude Code's.
pub(super) const PREFIX: &str = "omp:";

/// The newest sessions under `home`.
pub(super) fn sessions(home: &Path) -> Vec<Session> {
    let root = home.join(".omp").join("agent").join("sessions");
    files::newest(&root)
        .into_iter()
        .filter_map(session)
        .collect()
}

fn session(file: Found) -> Option<Session> {
    let id = format!("{PREFIX}{}", file.path.file_stem()?.to_str()?);
    let head = files::head(&file.path);
    let header = head.iter().find(|line| line["type"] == "session")?;
    let folder = header["cwd"].as_str()?.to_owned();
    let named = head.iter().find_map(|line| {
        matches!(line["type"].as_str(), Some("title" | "session"))
            .then(|| line["title"].as_str())?
    });
    let name = named.map(title).or_else(|| {
        let mut said = head.iter().flat_map(lines_of);
        said.find(|line| line.kind == PastKind::User)
            .map(|line| title(&line.text))
    })?;
    Some(Session {
        id,
        folder,
        title: name,
        file,
        account: None,
    })
}

/// The conversation of a session file, in reading order.
pub(super) fn conversation(path: &Path) -> Vec<PastLine> {
    files::tail(path).iter().flat_map(lines_of).collect()
}

fn lines_of(record: &Value) -> Vec<PastLine> {
    if record["type"] != "message" {
        return Vec::new();
    }
    let message = &record["message"];
    let kind = match message["role"].as_str() {
        Some("user") => PastKind::User,
        Some("assistant") => PastKind::Text,
        Some("toolResult") => PastKind::Result,
        _ => return Vec::new(),
    };
    let at = record["timestamp"].as_str().and_then(parse_iso_millis);
    let line = |kind, text: String| PastLine { at, kind, text };
    if let Some(text) = message["content"].as_str() {
        return vec![line(kind, text.to_owned())];
    }
    let blocks = message["content"].as_array();
    blocks
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|block| match block["type"].as_str()? {
            "text" => Some(line(kind, block["text"].as_str()?.to_owned())),
            "toolCall" => {
                let arguments = &block["arguments"];
                let subject = ["path", "command", "pattern"]
                    .iter()
                    .find_map(|key| arguments[*key].as_str());
                let text = format!(
                    "{} {}",
                    block["name"].as_str()?,
                    subject.unwrap_or_default()
                );
                Some(line(PastKind::Tool, text.trim_end().to_owned()))
            }
            _ => None,
        })
        .collect()
}
