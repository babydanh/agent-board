//! The storage page: archived work items, past sessions (activity.db), `OpenViking` memory and proof
//! files (port of `server/src/library/storage.ts` and `storageHelpers.ts`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone as _, Utc};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use super::error::LibraryError;
use super::exec;
use super::jsre::{WS, re, split_lines, trim_js};
use super::paths;

const ARCHIVE_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const PROOF_MAX_FILES: usize = 500;
const PROOF_PATH_CACHE_MAX: usize = 1000;
const PROOF_MAX_DEPTH: usize = 6;
const PROOF_REPOSITORIES: [&str; 3] = [
    "HethongBackendApi_QuanlyGiaiDau",
    "HethongFrontEndWeb_QLgiaidau",
    "HethongFrontEndApp_QLgiaidau",
];
/// `LIBRARY_PROOF_MEDIA_TYPE_BY_EXTENSION`.
const PROOF_MEDIA_TYPES: [(&str, &str); 10] = [
    (".png", "image/png"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".webp", "image/webp"),
    (".gif", "image/gif"),
    (".mp4", "video/mp4"),
    (".webm", "video/webm"),
    (".html", "text/html"),
    (".json", "application/json"),
    (
        ".xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
];
const OV_TIMEOUT: Duration = Duration::from_secs(20);
const OV_MAX_BUFFER: usize = 1024 * 1024;
const LEDGER_BUSY_TIMEOUT: Duration = Duration::from_millis(5_000);
const SESSIONS_SQL: &str = "SELECT session_id, cwd, agent_kind, agent_name, started_at, last_seen, \
    ended_at, state FROM sessions ORDER BY (ended_at IS NULL) DESC, COALESCE(heartbeat, last_seen) DESC";
const EVENTS_SQL: &str = "SELECT id, session_id, kind, path, path_key, repo FROM events \
    WHERE ts >= ? ORDER BY ts, id";

/// The media type of a proof file extension (lower case, with the dot).
pub(crate) fn media_type(extension: &str) -> Option<&'static str> {
    PROOF_MEDIA_TYPES
        .iter()
        .find(|(known, _)| *known == extension)
        .map(|(_, media)| *media)
}

/// `String.prototype.slice(0, units)` by UTF-16 code units (a split surrogate pair is dropped).
fn slice_utf16(text: &str, units: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for c in text.chars() {
        used += c.len_utf16();
        if used > units {
            break;
        }
        out.push(c);
    }
    out
}

/// A pattern for `word` that ignores ASCII case only (JavaScript's `/i` does not fold `ſ` or `K` to ASCII).
fn ascii_ci(word: &str) -> String {
    word.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                regex::escape(&c.to_string())
            }
        })
        .collect()
}

static BEARER: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?-u:\b)({}[{WS}]+)[A-Za-z0-9._~+/-]+=*",
        ascii_ci("Bearer")
    ))
});
static NAMED_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    let names = [
        format!("{}[_-]?{}", ascii_ci("api"), ascii_ci("key")),
        format!("{}[_-]?{}", ascii_ci("access"), ascii_ci("token")),
        format!("{}[_-]?{}", ascii_ci("refresh"), ascii_ci("token")),
        ascii_ci("password"),
        ascii_ci("secret"),
        ascii_ci("authorization"),
    ];
    re(&format!(
        r#"(?-u:\b)((?:{})[{WS}]*[:=][{WS}]*)["']?[^{WS}"',;]+"#,
        names.join("|")
    ))
});
static TOKEN_SHAPES: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?-u:\b)(?:sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{16,})(?-u:\b)",
    )
});
static ISO_DATE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^([+-]\d{6}|\d{4})(?:-(\d{2})(?:-(\d{2}))?)?(?:T(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d+))?)?(Z|[+-]\d{2}:\d{2})?)?$",
    )
});

/// `redactOpenVikingSecrets`.
pub(crate) fn redact_secrets(value: &str) -> String {
    let bearer = BEARER.replace_all(value, "${1}[redacted]");
    let named = NAMED_SECRET.replace_all(&bearer, "${1}[redacted]");
    TOKEN_SHAPES.replace_all(&named, "[redacted]").into_owned()
}

fn text_of(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn plain_line_results(output: &str) -> Vec<Value> {
    split_lines(output)
        .into_iter()
        .map(trim_js)
        .filter(|line| !line.is_empty())
        .take(10)
        .enumerate()
        .map(|(index, line)| {
            json!({
                "id": format!("ov:{index}:{}", redact_secrets(&slice_utf16(line, 80))),
                "kind": "openViking",
                "title": redact_secrets(&slice_utf16(line, 120)),
                "description": redact_secrets(line),
            })
        })
        .collect()
}

/// `parseOpenVikingOutput`.
pub(crate) fn parse_openviking_output(output: &str) -> Vec<Value> {
    let json_start = output.find(['{', '[']);
    let text = json_start.map_or(output, |at| &output[at..]);
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return plain_line_results(output);
    };
    let payload = parsed
        .get("result")
        .filter(|inner| inner.is_object())
        .unwrap_or(&parsed);
    let empty = Vec::new();
    let rows: &Vec<Value> = match payload {
        Value::Array(items) => items,
        Value::Object(_) => ["results", "items", "memories", "resources"]
            .iter()
            .find_map(|key| payload.get(*key).and_then(Value::as_array))
            .unwrap_or(&empty),
        _ => &empty,
    };
    rows.iter()
        .take(10)
        .enumerate()
        .filter_map(|(index, entry)| {
            if !entry.is_object() {
                return None;
            }
            let uri = redact_secrets(
                &text_of(entry, "uri")
                    .or_else(|| text_of(entry, "id"))
                    .or_else(|| text_of(entry, "path"))
                    .unwrap_or_default(),
            );
            if uri.is_empty() {
                return None;
            }
            let summary = ["summary", "abstract", "description", "content"]
                .iter()
                .find_map(|key| text_of(entry, key))
                .unwrap_or_default();
            let mut result = json!({
                "id": format!("ov:{index}:{uri}"),
                "kind": "openViking",
                "title": uri,
                "uri": uri,
                "description": redact_secrets(&summary),
            });
            if entry
                .get("score")
                .and_then(Value::as_f64)
                .is_some_and(f64::is_finite)
            {
                result["score"] = entry["score"].clone();
            }
            Some(result)
        })
        .collect()
}

/// `Date.parse` of an ISO 8601 string, in milliseconds; `None` for anything else (`NaN`). A date
/// without a time is UTC; a date and time without an offset is local time, as in JavaScript.
pub(crate) fn parse_iso_millis(text: &str) -> Option<i64> {
    let caps = ISO_DATE.captures(text)?;
    let number = |at: usize, default: u32| {
        caps.get(at)
            .map_or(Some(default), |m| m.as_str().parse().ok())
    };
    let year: i32 = caps[1].parse().ok()?;
    if &caps[1] == "-000000" {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(year, number(2, 1)?, number(3, 1)?)?;
    let Some(hour) = caps.get(4).and_then(|m| m.as_str().parse::<u32>().ok()) else {
        return Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis());
    };
    let minute = number(5, 0)?;
    let second = number(6, 0)?;
    let fraction = caps.get(7).map_or(0, |m| {
        let digits: String = m.as_str().chars().chain("00".chars()).take(3).collect();
        digits.parse().unwrap_or(0)
    });
    let (date, hour) = if hour == 24 && minute == 0 && second == 0 && fraction == 0 {
        (date.succ_opt()?, 0)
    } else if hour > 23 {
        return None;
    } else {
        (date, hour)
    };
    let naive: NaiveDateTime = date.and_time(NaiveTime::from_hms_milli_opt(
        hour,
        minute,
        second.min(59),
        fraction,
    )?);
    if second > 59 {
        return None;
    }
    match caps.get(8).map(|m| m.as_str()) {
        Some("Z") => Some(naive.and_utc().timestamp_millis()),
        Some(offset) => {
            let sign = if offset.starts_with('-') { -1 } else { 1 };
            let hours: i64 = offset[1..3].parse().ok()?;
            let minutes: i64 = offset[4..6].parse().ok()?;
            Some(naive.and_utc().timestamp_millis() - sign * (hours * 60 + minutes) * 60_000)
        }
        None => Some(Local.from_local_datetime(&naive).earliest().map_or_else(
            || naive.and_utc().timestamp_millis(),
            |local| local.timestamp_millis(),
        )),
    }
}

/// `new Date(ms).toISOString()`.
fn iso_string(millis: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(millis).map_or_else(String::new, |time| {
        time.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
    })
}

/// The text a filter field holds: `value?.trim().toLocaleLowerCase() ?? ''`.
pub(crate) fn filter_text(request: &Value, key: &str) -> Result<String, LibraryError> {
    match request.get(key) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(trim_js(text).to_lowercase()),
        Some(_) => Err(LibraryError::other(format!("{key} is not a string"))),
    }
}

fn contains_lower(value: Option<&str>, needle: &str) -> bool {
    value.is_some_and(|text| text.to_lowercase().contains(needle))
}

/// `workItemArchivedAt`: when a finished, not later restored item ended.
fn archived_at(item: &Value) -> Option<i64> {
    let status = item.get("status").and_then(Value::as_str)?;
    if !["done", "failed", "dismissed"].contains(&status) {
        return None;
    }
    let ended = parse_iso_millis(item.get("updatedAt").and_then(Value::as_str)?)?;
    let restored = item
        .get("restoredAt")
        .map(|value| value.as_str().and_then(parse_iso_millis));
    match restored {
        Some(Some(at)) if at >= ended => None,
        _ => Some(ended),
    }
}

/// `filterArchivedWorkItems` with `query` and `repo` already trimmed and lower-cased.
pub(crate) fn filter_archived(items: &[Value], query: &str, repo: &str, now_ms: i64) -> Vec<Value> {
    items
        .iter()
        .filter(|item| {
            if archived_at(item).is_none_or(|ended| ended >= now_ms - ARCHIVE_AGE_MS) {
                return false;
            }
            let item_repo = item.get("repo").and_then(Value::as_str);
            if !repo.is_empty() && !contains_lower(Some(item_repo.unwrap_or("")), repo) {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            let assignee_fields = ["kind", "paneId", "sessionId", "name"];
            let assignee = item.get("assignee").unwrap_or(&Value::Null);
            let joined = assignee_fields
                .iter()
                .filter_map(|key| text_of(assignee, key))
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            [
                item.get("text").and_then(Value::as_str),
                item_repo,
                Some(joined.as_str()),
            ]
            .iter()
            .any(|value| contains_lower(*value, query))
        })
        .cloned()
        .collect()
}

/// A work item of the archive as a storage result.
pub(crate) fn work_item_result(item: &Value) -> Value {
    let assignee = item.get("assignee").unwrap_or(&Value::Null);
    let who = ["agent"]
        .iter()
        .find_map(|key| text_of(item, key))
        .or_else(|| text_of(assignee, "sessionId"))
        .or_else(|| text_of(assignee, "paneId"))
        .or_else(|| text_of(assignee, "kind"));
    let mut result = json!({
        "id": item.get("id"),
        "kind": "workItems",
        "title": item.get("text"),
        "description": item.get("reason"),
        "assignee": who,
        "status": item.get("status"),
        "timestamp": item.get("updatedAt"),
    });
    if let Some(repo) = item.get("repo") {
        result["repo"] = repo.clone();
    }
    result
}

/// A row of `sessions` in activity.db.
#[derive(Debug, Clone, Default)]
pub(crate) struct SessionRow {
    pub(crate) session_id: String,
    pub(crate) cwd: Option<String>,
    pub(crate) agent_kind: Option<String>,
    pub(crate) agent_name: Option<String>,
    pub(crate) started_at: Option<String>,
    pub(crate) last_seen: Option<String>,
    pub(crate) ended_at: Option<String>,
    pub(crate) state: Option<String>,
}

/// A row of `events` in activity.db.
#[derive(Debug, Clone, Default)]
pub(crate) struct EventRow {
    pub(crate) id: i64,
    pub(crate) session_id: String,
    pub(crate) kind: String,
    pub(crate) path: Option<String>,
    pub(crate) path_key: Option<String>,
    pub(crate) repo: Option<String>,
}

fn normalize_agent_kind(kind: Option<&str>) -> &'static str {
    match kind {
        Some("claude") => "claude",
        Some("agy") => "agy",
        Some("sub") => "sub",
        _ => "main",
    }
}

/// JavaScript's `String(value)` for a request field that is a date.
fn js_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => String::new(),
    }
}

/// One end of the date range of a session search.
enum Bound {
    Open,
    /// `Date.parse` gave `NaN`: every comparison with it is false, so nothing matches.
    Invalid,
    At(i64),
}

impl Bound {
    fn or(&self, open: i64) -> i64 {
        match self {
            Self::At(millis) => *millis,
            Self::Open | Self::Invalid => open,
        }
    }
}

fn day_bound(request: &Value, key: &str, time: &str) -> Bound {
    let Some(value) = request.get(key).filter(|value| super::jsre::truthy(value)) else {
        return Bound::Open;
    };
    parse_iso_millis(&format!("{}T{time}Z", js_text(value))).map_or(Bound::Invalid, Bound::At)
}

/// What the events say about each session: the repos it touched and the files it edited.
struct EventIndex<'a> {
    edits: HashMap<&'a str, HashSet<String>>,
    repos: HashMap<&'a str, Vec<&'a str>>,
}

fn index_events(events: &[EventRow]) -> EventIndex<'_> {
    let mut index = EventIndex {
        edits: HashMap::new(),
        repos: HashMap::new(),
    };
    for event in events {
        if let Some(repo) = event.repo.as_deref().filter(|repo| !repo.is_empty()) {
            let repos = index.repos.entry(&event.session_id).or_default();
            if !repos.contains(&repo) {
                repos.push(repo);
            }
        }
        if event.kind == "edit" || event.kind == "write" {
            let key = event
                .path_key
                .clone()
                .or_else(|| event.path.clone())
                .or_else(|| event.repo.clone())
                .unwrap_or_else(|| event.id.to_string());
            index
                .edits
                .entry(&event.session_id)
                .or_default()
                .insert(key);
        }
    }
    index
}

/// The storage result of one session.
fn session_result(
    session: &SessionRow,
    kind: &str,
    repos: &[&str],
    edited: usize,
    transcript: Option<&String>,
) -> Value {
    let timestamp = session
        .started_at
        .as_deref()
        .or(session.last_seen.as_deref())
        .unwrap_or("");
    let ended = session
        .ended_at
        .as_deref()
        .or(session.last_seen.as_deref())
        .unwrap_or("");
    let title = match session
        .agent_name
        .as_deref()
        .filter(|name| !name.is_empty())
    {
        Some(name) => format!("{kind} · {name}"),
        None => kind.to_owned(),
    };
    let mut result = json!({
        "id": format!("session:{}", session.session_id),
        "kind": "sessions",
        "title": title,
        "description": format!("{timestamp} — {ended}"),
        "timestamp": timestamp,
        "editedFileCount": edited,
    });
    if let Some(repo) = repos.first() {
        result["repo"] = json!(repo);
    }
    if let Some(cwd) = &session.cwd {
        result["cwd"] = json!(cwd);
    }
    if let Some(path) = transcript {
        result["transcriptPath"] = json!(path);
    }
    if let Some(state) = &session.state {
        result["status"] = json!(state);
    }
    result
}

/// `filterSessionRows`: the sessions that match the request, as storage results.
///
/// # Errors
/// A filter field that is not a string.
pub(crate) fn filter_sessions(
    sessions: &[SessionRow],
    events: &[EventRow],
    request: &Value,
    transcripts: &HashMap<String, String>,
) -> Result<Vec<Value>, LibraryError> {
    let query = filter_text(request, "query")?;
    let repo_filter = filter_text(request, "repo")?;
    let (from, to) = match (
        day_bound(request, "from", "00:00:00.000"),
        day_bound(request, "to", "23:59:59.999"),
    ) {
        (Bound::Invalid, _) | (_, Bound::Invalid) => return Ok(Vec::new()),
        (from, to) => (from.or(i64::MIN), to.or(i64::MAX)),
    };
    let index = index_events(events);
    let agent_type = request
        .get("agentType")
        .filter(|value| super::jsre::truthy(value));
    let mut results = Vec::new();
    for session in sessions {
        let kind = normalize_agent_kind(session.agent_kind.as_deref());
        let timestamp = session
            .started_at
            .as_deref()
            .or(session.last_seen.as_deref())
            .unwrap_or("");
        let repos: &[&str] = index
            .repos
            .get(session.session_id.as_str())
            .map_or(&[], Vec::as_slice);
        let cwd = session.cwd.as_deref();
        let searchable = [
            cwd,
            session.agent_name.as_deref(),
            Some(session.session_id.as_str()),
        ];
        let matches = agent_type.is_none_or(|wanted| wanted.as_str() == Some(kind))
            && parse_iso_millis(timestamp).is_some_and(|time| (from..=to).contains(&time))
            && (repo_filter.is_empty()
                || repos
                    .iter()
                    .any(|repo| contains_lower(Some(repo), &repo_filter))
                || contains_lower(Some(cwd.unwrap_or("")), &repo_filter))
            && (query.is_empty()
                || searchable
                    .iter()
                    .any(|value| contains_lower(*value, &query))
                || repos.iter().any(|repo| contains_lower(Some(repo), &query)));
        if matches {
            let edited = index
                .edits
                .get(session.session_id.as_str())
                .map_or(0, HashSet::len);
            results.push(session_result(
                session,
                kind,
                repos,
                edited,
                transcripts.get(&session.session_id),
            ));
        }
    }
    Ok(results)
}

fn text_column(row: &rusqlite::Row<'_>, at: usize) -> Option<String> {
    use rusqlite::types::ValueRef;
    match row.get_ref(at) {
        Ok(ValueRef::Text(text)) => Some(String::from_utf8_lossy(text).into_owned()),
        _ => None,
    }
}

/// The sessions and events of activity.db; a missing or unreadable database reads as empty.
fn read_ledger(database: &str) -> (Vec<SessionRow>, Vec<EventRow>) {
    let read = || -> rusqlite::Result<(Vec<SessionRow>, Vec<EventRow>)> {
        if !Path::new(database).exists() {
            return Ok((Vec::new(), Vec::new()));
        }
        let connection = Connection::open_with_flags(
            database,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(LEDGER_BUSY_TIMEOUT)?;
        let sessions = connection
            .prepare(SESSIONS_SQL)?
            .query_map([], |row| {
                Ok(SessionRow {
                    session_id: text_column(row, 0).unwrap_or_default(),
                    cwd: text_column(row, 1),
                    agent_kind: text_column(row, 2),
                    agent_name: text_column(row, 3),
                    started_at: text_column(row, 4),
                    last_seen: text_column(row, 5),
                    ended_at: text_column(row, 6),
                    state: text_column(row, 7),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let events = connection
            .prepare(EVENTS_SQL)?
            .query_map(["0000-01-01T00:00:00.000Z"], |row| {
                Ok(EventRow {
                    id: row.get::<_, Option<i64>>(0)?.unwrap_or(0),
                    session_id: text_column(row, 1).unwrap_or_default(),
                    kind: text_column(row, 2).unwrap_or_default(),
                    path: text_column(row, 3),
                    path_key: text_column(row, 4),
                    repo: text_column(row, 5),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((sessions, events))
    };
    read().unwrap_or_default()
}

/// `findSessionTranscripts`: the transcript file of each wanted session id.
fn find_transcripts(home: &str, wanted: &HashSet<&str>) -> HashMap<String, String> {
    let mut matches = HashMap::new();
    let roots = [
        paths::join(home, &[".omp", "agent", "sessions"]),
        paths::join(home, &[".claude", "projects"]),
    ];
    for root in roots {
        let Ok(directories) = fs::read_dir(&root) else {
            continue;
        };
        for directory in directories.flatten().take(2000) {
            if !directory.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let project = paths::join(&root, &[&directory.file_name().to_string_lossy()]);
            let Ok(files) = fs::read_dir(&project) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                let Some(stem) = name.strip_suffix(".jsonl") else {
                    continue;
                };
                if !file.file_type().is_ok_and(|kind| kind.is_file()) {
                    continue;
                }
                let session_id = stem.rsplit_once('_').map_or(stem, |(_, id)| id);
                if wanted.contains(session_id) {
                    matches.insert(session_id.to_owned(), paths::join(&project, &[&name]));
                }
            }
        }
    }
    matches
}

/// `searchSessions`.
pub(crate) fn search_sessions(home: &str, request: &Value) -> Result<Vec<Value>, LibraryError> {
    let (sessions, events) = read_ledger(&paths::join(home, &[".omp", "agent", "activity.db"]));
    let wanted: HashSet<&str> = sessions
        .iter()
        .map(|session| session.session_id.as_str())
        .collect();
    let transcripts = find_transcripts(home, &wanted);
    filter_sessions(&sessions, &events, request, &transcripts)
}

/// `searchOpenViking`: `ov find` through the `ov` CLI, as JSON when it can.
pub(crate) async fn search_open_viking(query: &str) -> Result<Vec<Value>, LibraryError> {
    let failed = || {
        LibraryError::user("Không thể tìm trong OpenViking. Hãy kiểm tra công cụ ov rồi thử lại.")
    };
    let normalized = trim_js(&slice_utf16(query, 200)).to_owned();
    if normalized.is_empty() {
        return Ok(Vec::new());
    }
    let program = if cfg!(windows) { "ov.exe" } else { "ov" };
    let help = exec::run(program, &["find", "--help"], OV_TIMEOUT, OV_MAX_BUFFER)
        .await
        .ok()
        .filter(|output| output.code == 0)
        .ok_or_else(failed)?;
    let help_text = format!("{}\n{}", help.stdout, help.stderr);
    let mut args = vec![
        "find".to_owned(),
        normalized,
        "-n".to_owned(),
        "10".to_owned(),
    ];
    if help_text.contains("--output") && help_text.contains("json") {
        args.extend(["--output".to_owned(), "json".to_owned()]);
    }
    let result = exec::run(program, &args, OV_TIMEOUT, OV_MAX_BUFFER)
        .await
        .ok()
        .filter(|output| output.code == 0)
        .ok_or_else(failed)?;
    Ok(parse_openviking_output(&result.stdout))
}

/// The proof files shown so far by id, oldest forgotten first past the cap (`proofPaths`).
#[derive(Debug)]
pub(crate) struct ProofIndex {
    cap: usize,
    paths: HashMap<String, String>,
    order: VecDeque<String>,
}

impl ProofIndex {
    /// An index of at most `LIBRARY_PROOF_PATH_CACHE_MAX` ids.
    pub(crate) fn new() -> Self {
        Self::with_cap(PROOF_PATH_CACHE_MAX)
    }

    /// An index of at most `cap` ids.
    pub(crate) fn with_cap(cap: usize) -> Self {
        Self {
            cap,
            paths: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// Remembers `path` under `id`, forgetting the oldest id first when the index is full.
    pub(crate) fn insert(&mut self, id: String, path: String) {
        if self.paths.len() >= self.cap
            && let Some(oldest) = self.order.pop_front()
        {
            self.paths.remove(&oldest);
        }
        if self.paths.insert(id.clone(), path).is_none() {
            self.order.push_back(id);
        }
    }

    /// The path of `id`.
    pub(crate) fn get(&self, id: &str) -> Option<&str> {
        self.paths.get(id).map(String::as_str)
    }
}

/// `proofRoots`: the report folders of the repos and their worktrees.
fn proof_roots(project_root: &str) -> Vec<String> {
    let mut roots = Vec::new();
    for repository in PROOF_REPOSITORIES {
        let repo_root = paths::join(project_root, &[repository]);
        roots.push(paths::join(&repo_root, &["build", "reports"]));
        let worktrees = paths::join(project_root, &[&format!("{repository}.worktrees")]);
        let Ok(entries) = fs::read_dir(&worktrees) else {
            continue;
        };
        for entry in entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        {
            roots.push(paths::join(
                &worktrees,
                &[&entry.file_name().to_string_lossy(), "build", "reports"],
            ));
        }
    }
    roots
}

fn visit_reports(directory: &str, found: &mut Vec<String>, depth: usize) {
    if depth > PROOF_MAX_DEPTH || found.len() >= PROOF_MAX_FILES {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if found.len() >= PROOF_MAX_FILES {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let candidate = paths::join(directory, &[&name]);
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            visit_reports(&candidate, found, depth + 1);
        } else if kind.is_file() && media_type(&paths::extname(&name).to_lowercase()).is_some() {
            found.push(candidate);
        }
    }
}

/// `listProofFiles`: up to 500 proof files under the report folders, six levels deep.
pub(crate) fn list_proof_files(project_root: &str) -> Vec<String> {
    let mut found = Vec::new();
    for reports_root in proof_roots(project_root) {
        visit_reports(&reports_root, &mut found, 0);
        if found.len() >= PROOF_MAX_FILES {
            break;
        }
    }
    found
}

/// The real path of `path` as Node's `fs.realpath` prints it (no `\\?\` prefix on Windows).
fn real_path(path: &str) -> Option<String> {
    let canonical = fs::canonicalize(path).ok()?.to_string_lossy().into_owned();
    Some(match canonical.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => canonical
            .strip_prefix(r"\\?\")
            .map_or(canonical.clone(), str::to_owned),
    })
}

/// `proofPathIsWithinRoot`.
pub(crate) fn path_within(candidate: &str, root: &str) -> bool {
    let segments = |text: &str| -> Vec<String> {
        text.split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .map(|part| {
                if cfg!(windows) {
                    part.to_lowercase()
                } else {
                    part.to_owned()
                }
            })
            .collect()
    };
    let (inside, base) = (segments(candidate), segments(root));
    inside.len() >= base.len() && inside[..base.len()] == base[..]
}

/// `resolveProofPathFromMap`: the real path of `candidate` when no segment is `..` and it lies
/// inside one of `roots`.
///
/// # Errors
/// `()` for any other case.
pub(crate) fn resolve_proof_candidate(candidate: &str, roots: &[String]) -> Result<String, ()> {
    if candidate.split(['/', '\\']).any(|part| part == "..") {
        return Err(());
    }
    let canonical = real_path(candidate).ok_or(())?;
    roots
        .iter()
        .filter_map(|root| real_path(root))
        .any(|root| path_within(&canonical, &root))
        .then_some(canonical)
        .ok_or(())
}

/// `allowedProofRoots`: the repos (and worktrees) whose real path lies inside the project folder.
fn allowed_proof_roots(project_root: &str) -> Vec<String> {
    let Some(project) = real_path(project_root) else {
        return Vec::new();
    };
    proof_roots(project_root)
        .iter()
        .filter_map(|reports| real_path(&paths::dirname(&paths::dirname(reports))))
        .filter(|repo| path_within(repo, &project))
        .collect()
}

/// A random UUID (version 4).
fn random_uuid() -> Result<String, LibraryError> {
    let secret = pa_rpc::Secret::generate()?;
    let hex = secret.expose();
    let mut digits: Vec<char> = hex.chars().take(32).collect();
    if digits.len() < 32 {
        return Err(LibraryError::other("no random source"));
    }
    digits[12] = '4';
    digits[16] = ['8', '9', 'a', 'b']
        [usize::from(u8::try_from(digits[16].to_digit(16).unwrap_or(0)).unwrap_or(0)) % 4];
    let text: String = digits.into_iter().collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &text[..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..]
    ))
}

/// The proof ids handed out so far, and where the proof folders are.
#[derive(Debug)]
pub(crate) struct Proofs {
    project_root: String,
    index: Mutex<ProofIndex>,
}

impl Proofs {
    /// Proofs under `project_root` (production: `V:/Duancanhan/Project_QuanLyGiaiDau`).
    pub(crate) fn new(project_root: String) -> Self {
        Self {
            project_root,
            index: Mutex::new(ProofIndex::new()),
        }
    }

    /// `searchProofs(query)`.
    pub(crate) fn search(&self, query: &str) -> Result<Vec<Value>, LibraryError> {
        let normalized = trim_js(query).to_lowercase();
        let mut results = Vec::new();
        for file_path in list_proof_files(&self.project_root) {
            if !normalized.is_empty() && !file_path.to_lowercase().contains(&normalized) {
                continue;
            }
            let id = random_uuid()?;
            self.index
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id.clone(), file_path.clone());
            let file_name = paths::basename(&file_path);
            let extension = paths::extname(&file_path).to_lowercase();
            let modified = fs::metadata(&file_path)?.modified()?;
            let millis = modified
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0));
            results.push(json!({
                "id": id,
                "kind": "proofs",
                "title": file_name,
                "description": file_name,
                "proofUrl": format!("/api/library/proofs/{id}"),
                "mediaType": media_type(&extension),
                "timestamp": iso_string(millis),
            }));
        }
        Ok(results)
    }

    /// `resolveProofPath(proofId)`.
    pub(crate) fn resolve(&self, proof_id: &str) -> Result<String, LibraryError> {
        let candidate = self
            .index
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(proof_id)
            .map(str::to_owned)
            .ok_or_else(|| LibraryError::user("Không tìm thấy tệp minh chứng."))?;
        let roots = allowed_proof_roots(&self.project_root);
        resolve_proof_candidate(&candidate, &roots).map_err(|()| {
            LibraryError::user("Đường dẫn tệp minh chứng không hợp lệ hoặc tệp không còn tồn tại.")
        })
    }

    /// Holds the id map (tests: proves a lookup does not run where it must not block).
    #[cfg(test)]
    pub(crate) fn hold_index(&self) -> std::sync::MutexGuard<'_, ProofIndex> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets every id (a Node generation ended: a Node restart cleared them too).
    pub(crate) fn clear(&self) {
        *self.index.lock().unwrap_or_else(PoisonError::into_inner) = ProofIndex::new();
    }
}
