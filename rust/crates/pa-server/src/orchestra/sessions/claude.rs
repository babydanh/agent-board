//! Claude Code's `<config>/projects/<folder>/<session id>.jsonl`, and the record it keeps of each
//! running process in `<config>/sessions/<pid>.json`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use pa_domain::company::pool::parse_iso_millis;
use pa_domain::company::session_log::is_session_log_id;
use pa_orchestra::conductor::Chosen;
use pa_orchestra::contract::{PastKind, PastLine};
use serde_json::Value;

use super::files::{self, Found};
use crate::orchestra::shared::redact::redact;

/// What of a tool's input says what the call was about.
const SUBJECT_KEYS: [&str; 6] = [
    "file_path",
    "command",
    "pattern",
    "url",
    "path",
    "description",
];
const TITLE_CHARS: usize = 80;

/// A config folder of Claude Code.
pub(in crate::orchestra) struct Home {
    pub(in crate::orchestra) dir: PathBuf,
    /// Whose it is; `None`: the standard one.
    pub(in crate::orchestra) account: Option<Chosen>,
}

/// One session file that holds a conversation.
pub(in crate::orchestra) struct Session {
    pub(in crate::orchestra) id: String,
    pub(in crate::orchestra) folder: String,
    /// Without what looks like a secret.
    pub(in crate::orchestra) title: String,
    pub(in crate::orchestra) file: Found,
    /// The account whose folder it is in.
    pub(in crate::orchestra) account: Option<Chosen>,
}

/// The newest sessions under each of `homes`, newest first; of copies the newest.
pub(in crate::orchestra) fn sessions(homes: &[Home]) -> Vec<Session> {
    let of_home = |home: &Home| {
        let found = files::newest(&home.dir.join("projects"));
        let account = home.account.clone();
        let sessions = found.into_iter().filter_map(session);
        sessions.map(move |found| Session {
            account: account.clone(),
            ..found
        })
    };
    let mut all: Vec<Session> = homes.iter().flat_map(of_home).collect();
    all.sort_by_key(|session| std::cmp::Reverse(session.file.modified));
    let mut seen = HashSet::new();
    all.retain(|session| seen.insert(session.id.clone()));
    all
}

/// When a session was last written; `id` is a session id.
pub(super) fn written(claude_home: &Path, id: &str) -> Option<SystemTime> {
    let folders = fs::read_dir(claude_home.join("projects")).ok()?.flatten();
    let files = folders.map(|folder| folder.path().join(format!("{id}.jsonl")));
    let times = files.filter_map(|file| fs::metadata(file).ok()?.modified().ok());
    times.max()
}

fn session(file: Found) -> Option<Session> {
    let id = file.path.file_stem()?.to_str()?.to_owned();
    if !is_session_log_id(&id) {
        return None;
    }
    let head = files::head(&file.path);
    let folder = head
        .iter()
        .find_map(|line| line["cwd"].as_str())?
        .to_owned();
    let said = head.iter().flat_map(lines_of);
    let first = said.into_iter().find(|line| line.kind == PastKind::User)?;
    Some(Session {
        id,
        folder,
        title: title(&first.text),
        file,
        account: None,
    })
}

/// The first line of what was asked, redacted first: a secret cut short no longer looks like one.
pub(super) fn title(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty());
    let line = line.unwrap_or_default().trim();
    redact(line).chars().take(TITLE_CHARS).collect()
}

/// The conversation of a session file, in reading order.
pub(in crate::orchestra) fn conversation(path: &Path) -> Vec<PastLine> {
    files::tail(path).iter().flat_map(lines_of).collect()
}

/// The lines one record of the file holds; records about the program itself hold none.
fn lines_of(record: &Value) -> Vec<PastLine> {
    let user = match record["type"].as_str() {
        Some("user") => true,
        Some("assistant") => false,
        _ => return Vec::new(),
    };
    if record["isMeta"] == true || record["isSidechain"] == true {
        return Vec::new();
    }
    let at = record["timestamp"].as_str().and_then(parse_iso_millis);
    let line = |kind, text: String| PastLine { at, kind, text };
    let content = &record["message"]["content"];
    if let Some(text) = content.as_str() {
        let said =
            said(text).map(|text| line(if user { PastKind::User } else { PastKind::Text }, text));
        return said.into_iter().collect();
    }
    let blocks = content.as_array().map_or(&[][..], Vec::as_slice);
    blocks
        .iter()
        .filter_map(|block| match block["type"].as_str()? {
            "text" => {
                let kind = if user { PastKind::User } else { PastKind::Text };
                said(block["text"].as_str()?).map(|text| line(kind, text))
            }
            "tool_use" => {
                let subject = SUBJECT_KEYS
                    .iter()
                    .find_map(|key| block["input"][*key].as_str());
                let name = block["name"].as_str()?;
                let text = format!("{name} {}", subject.unwrap_or_default());
                Some(line(PastKind::Tool, text.trim_end().to_owned()))
            }
            "tool_result" => Some(line(PastKind::Result, result_text(&block["content"]))),
            _ => None,
        })
        .collect()
}

fn result_text(content: &Value) -> String {
    let parts = content.as_array().map_or(&[][..], Vec::as_slice);
    let joined = parts.iter().filter_map(|part| part["text"].as_str());
    content
        .as_str()
        .map_or_else(|| joined.collect::<Vec<_>>().join("\n"), str::to_owned)
}

/// What a person would read of a message: a slash command as it was typed, nothing of what the
/// program wrote for itself.
fn said(text: &str) -> Option<String> {
    let text = text.trim();
    let tagged = |tag: &str| {
        let (_, rest) = text.split_once(&format!("<{tag}>"))?;
        rest.split_once(&format!("</{tag}>"))
            .map(|(inner, _)| inner)
    };
    if let Some(command) = tagged("command-name") {
        let args = tagged("command-args").unwrap_or_default();
        return Some(format!("{command} {args}").trim_end().to_owned());
    }
    let own = [
        "<local-command",
        "<system-reminder>",
        "<task-notification>",
        "Caveat:",
    ];
    let shown = !text.is_empty() && !own.iter().any(|start| text.starts_with(start));
    shown.then(|| text.to_owned())
}

/// The sessions that have a running process on record.
pub(super) struct Running {
    pub(super) ids: HashSet<String>,
    /// A record of a running process could not be read: any session may be its.
    pub(super) doubt: bool,
}

/// An open terminal session, as the program records itself.
pub(in crate::orchestra) struct Record {
    pub(in crate::orchestra) pid: u32,
    pub(in crate::orchestra) session_id: String,
    pub(in crate::orchestra) name: String,
    pub(in crate::orchestra) folder: String,
    /// "idle", "busy" or "waiting"; empty when it does not say.
    pub(in crate::orchestra) status: String,
    /// Since when it is in that state.
    pub(in crate::orchestra) since: i64,
    /// When the program last wrote the record.
    pub(in crate::orchestra) written: i64,
}

/// The records of the sessions somebody typed into: not the ones a program drives.
pub(in crate::orchestra) fn records(claude_home: &Path) -> Vec<Record> {
    let entries = fs::read_dir(claude_home.join("sessions"));
    let paths = entries.into_iter().flatten().flatten();
    let record = |path: PathBuf| {
        let written = fs::metadata(&path).ok()?.modified().ok()?;
        let written = written.duration_since(std::time::UNIX_EPOCH).ok()?;
        let value: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        (value["kind"] == "interactive").then_some(())?;
        Some(Record {
            pid: u32::try_from(value["pid"].as_u64()?).ok()?,
            session_id: value["sessionId"].as_str()?.to_owned(),
            name: text("name"),
            folder: text("cwd"),
            status: text("status"),
            since: value["statusUpdatedAt"].as_i64()?,
            written: i64::try_from(written.as_millis()).ok()?,
        })
    };
    // Only the records: the files beside them hold keys and are never opened.
    paths
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(record)
        .collect()
}

/// `running` says whether a process is alive and can have written a record at that time.
pub(super) fn running(claude_home: &Path, running: impl Fn(u32, SystemTime) -> bool) -> Running {
    let mut found = Running {
        ids: HashSet::new(),
        doubt: false,
    };
    let entries = fs::read_dir(claude_home.join("sessions"));
    let paths = entries.into_iter().flatten().flatten();
    // Only the records: the files beside them hold keys and are never opened.
    let records = paths
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"));
    for path in records {
        let written = fs::metadata(&path).and_then(|file| file.modified());
        let written = written.unwrap_or_else(|_| SystemTime::now());
        let runs = |pid| running(pid, written);
        let record = fs::read(&path).ok();
        let record: Option<Value> = record.and_then(|b| serde_json::from_slice(&b).ok());
        let Some(record) = record else {
            // Its name is the process's id; a removed record is a process that has ended.
            let pid = path
                .file_stem()
                .and_then(|stem| stem.to_str()?.parse().ok());
            found.doubt |= path.exists() && pid.is_some_and(runs);
            continue;
        };
        let pid = record["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
        if pid.is_some_and(runs)
            && let Some(id) = record["sessionId"].as_str()
        {
            found.ids.insert(id.to_owned());
        }
    }
    found
}
