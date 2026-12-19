//! The sleep registry `omp-ngu.json` the omp sleep script keeps, judged
//! against herdr's live panes (port of `herdr/sleepingSessions.ts`).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use chrono::{DateTime, SecondsFormat, Utc};
use regex::Regex;
use serde_json::Value;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;

use super::json::{field, non_empty_field, str_field};
use super::node_path::{Style, basename_without};
use super::validate::is_pane_id;

/// Bytes of a session file read for its title; the title line is the file's first line.
const TITLE_HEAD_BYTES: u64 = 64 * 1024;
/// Titles keep at most this many characters, as the sanitizer in omp-ngu.ts does.
const TITLE_MAX_CHARS: usize = 80;
const TITLE_MIN_CHARS: usize = 3;
/// A run of JS `\s` (`sanitizeTitle` collapses each to one space). Not Rust's
/// `char::is_whitespace`: that counts NEL (U+0085) but not BOM (U+FEFF).
static TITLE_SPACE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"[\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]+").ok()
});
/// `TITLE_DROP_PATTERN` in sleepingSessions.ts. Not `char::is_alphanumeric`: that also keeps
/// `Other_Alphabetic` marks (Thai vowel signs) and circled letters, which `\p{L}\p{N}` drops.
static TITLE_DROP: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N} .,:;()/_+-]").ok());
const SID8_LENGTH: usize = 8;
/// A session asleep with its pane closed is offered for this long.
const CLOSED_SLEEP_MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The agent a session belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SleepAgent {
    Omp,
    Claude,
    Agy,
}

impl SleepAgent {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Omp => "omp",
            Self::Claude => "claude",
            Self::Agy => "agy",
        }
    }
}

/// One entry of omp-ngu.json.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SleepRecord {
    pane: String,
    terminal: String,
    file: String,
    cwd: String,
    sleeping: bool,
    /// When the session's exit was requested, as an ISO time.
    requested_at: String,
    requested_ms: i64,
    agent: SleepAgent,
    fresh: bool,
    closed: bool,
    title: Option<String>,
    workspace: Option<String>,
}

/// A herdr pane as `pane.list` describes it, reduced to the fields the judge reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PaneFact {
    pub(crate) pane_id: String,
    pub(crate) workspace_id: Option<String>,
    pub(crate) terminal_id: Option<String>,
    pub(crate) cwd: Option<String>,
    pub(crate) label: Option<String>,
    pub(crate) agent: Option<String>,
    pub(crate) session_file: Option<String>,
}

/// Why a registry record no longer names a sleeping session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SleepDropReason {
    ExitRequested,
    Superseded,
    PaneClosed,
    Awake,
    PaneChanged,
    OpenElsewhere,
    Expired,
}

impl SleepDropReason {
    /// `WAKE_REFUSALS` of `herdrLink.ts`.
    pub(crate) fn refusal(self) -> &'static str {
        match self {
            Self::ExitRequested => "Phiên omp vẫn đang thoát, chưa ngủ xong. Thử lại sau vài giây.",
            Self::Superseded => "Thông tin ngủ đông của phiên này đã cũ. Hãy làm mới bảng.",
            Self::PaneClosed => "Pane của phiên ngủ đông đã đóng, không thể đánh thức.",
            Self::Awake => "Pane này đang chạy agent, phiên không còn ngủ đông.",
            Self::PaneChanged => "Pane này đã dùng cho việc khác, không còn là phiên ngủ đông.",
            Self::OpenElsewhere => "Phiên này đang mở ở pane khác, không thể đánh thức ở đây.",
            Self::Expired => {
                "Phiên này ngủ quá 7 ngày nên bảng không mở lại nữa; mở tay bằng lệnh resume nếu cần."
            }
        }
    }
}

/// What waking a session whose pane the sleep closed needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClosedSleepWake {
    pub(crate) agent: SleepAgent,
    pub(crate) file: String,
    pub(crate) fresh: bool,
    pub(crate) cwd: String,
    pub(crate) workspace_id: Option<String>,
}

/// A record judged against the live panes, before its title is resolved.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SleepCandidate {
    Sleeping {
        pane_id: String,
        session_file: String,
        slept_at: String,
        cwd: Option<String>,
        workspace_id: Option<String>,
        label_title: Option<String>,
        closed: Option<ClosedSleepWake>,
    },
    Dropped {
        pane_id: String,
        reason: SleepDropReason,
    },
}

/// A session that is asleep and can be woken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SleepingSession {
    pub(crate) pane_id: String,
    pub(crate) title: String,
    pub(crate) session_file: String,
    pub(crate) slept_at: String,
    pub(crate) cwd: Option<String>,
    pub(crate) workspace_id: Option<String>,
}

/// A record judged and titled.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SleepJudgement {
    Sleeping {
        session: SleepingSession,
        closed: Option<ClosedSleepWake>,
    },
    Dropped {
        pane_id: String,
        reason: SleepDropReason,
    },
}

impl SleepJudgement {
    pub(crate) fn pane_id(&self) -> &str {
        match self {
            Self::Sleeping { session, .. } => &session.pane_id,
            Self::Dropped { pane_id, .. } => pane_id,
        }
    }
}

fn sleep_label() -> Option<Regex> {
    // The pane label omp-ngu.ts gives a sleeping session: `zz omp[: <viec>] #<sid8>`.
    Regex::new(r"(?i)^zz omp(?:: (.+?))? #([0-9a-f]{8})$").ok()
}

fn session_id_pattern() -> Option<Regex> {
    // omp session files end with the session uuid.
    Regex::new(r"(?i)_([0-9a-f-]{36})\.jsonl$").ok()
}

/// `Date.parse` of the ISO times the sleep script writes, in ms since the epoch.
fn parse_time(text: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.timestamp_millis())
}

/// `toISOString`: UTC with milliseconds.
pub(crate) fn iso(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Reads omp-ngu.json. Unusable entries are skipped and reported in the problem.
pub(crate) fn parse_sleep_registry(text: &str) -> (Vec<SleepRecord>, Option<String>) {
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return (
            Vec::new(),
            Some("Sleep registry is not valid JSON; treating it as empty.".to_owned()),
        );
    };
    let Some(entries) = parsed.as_array() else {
        return (
            Vec::new(),
            Some("Sleep registry is not a JSON array; treating it as empty.".to_owned()),
        );
    };
    let records: Vec<SleepRecord> = entries.iter().filter_map(to_sleep_record).collect();
    let skipped = entries.len() - records.len();
    if skipped == 0 {
        return (records, None);
    }
    (
        records,
        Some(format!(
            "Sleep registry: skipped {skipped} unusable entries."
        )),
    )
}

fn to_sleep_record(entry: &Value) -> Option<SleepRecord> {
    let pane = str_field(entry, "pane").filter(|pane| is_pane_id(pane))?;
    let terminal = str_field(entry, "terminal")?;
    let file = non_empty_field(entry, "file")?;
    let cwd = str_field(entry, "cwd")?;
    let sleeping = match str_field(entry, "phase")? {
        "sleeping" => true,
        "exit-requested" => false,
        _ => return None,
    };
    let requested_ms = parse_time(str_field(entry, "ts")?)?;
    let agent = match str_field(entry, "agent") {
        Some("claude") => SleepAgent::Claude,
        Some("agy") => SleepAgent::Agy,
        _ => SleepAgent::Omp,
    };
    Some(SleepRecord {
        pane: pane.to_owned(),
        terminal: terminal.to_owned(),
        file: file.to_owned(),
        cwd: cwd.to_owned(),
        sleeping,
        requested_at: iso(requested_ms),
        requested_ms,
        agent,
        fresh: field(entry, "fresh") == Some(&Value::Bool(true)),
        closed: field(entry, "closed") == Some(&Value::Bool(true)),
        title: non_empty_field(entry, "title").map(str::to_owned),
        workspace: non_empty_field(entry, "workspace").map(str::to_owned),
    })
}

/// The session id that identifies a session file across panes; the path stands in otherwise.
fn session_key(file: &str) -> String {
    session_id_pattern()
        .and_then(|pattern| pattern.captures(file))
        .and_then(|captures| captures.get(1))
        .map_or_else(|| file.to_owned(), |id| id.as_str().to_lowercase())
}

/// The board's id for a closed-pane sleep: `zz:` and 16 hex of the session key's SHA-256.
pub(crate) fn closed_sleep_id(session_key: &str) -> String {
    let digest = Sha256::digest(session_key.as_bytes());
    format!("zz:{}", hex(&digest[..8]))
}

/// Lowercase hex of `bytes`.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

struct Latest {
    by_pane: HashMap<String, usize>,
    by_file: HashMap<String, usize>,
}

/// `judgeSleepRecords`: judges every record against the live panes at `now_ms`.
pub(crate) fn judge_sleep_records(
    records: &[SleepRecord],
    panes: &[PaneFact],
    now_ms: i64,
) -> Vec<SleepCandidate> {
    let mut latest = Latest {
        by_pane: HashMap::new(),
        by_file: HashMap::new(),
    };
    for (index, record) in records.iter().enumerate() {
        // herdr hands a closed pane's id to a later pane, so a closed record claims no pane id.
        if !record.closed {
            latest.by_pane.insert(record.pane.clone(), index);
        }
        latest.by_file.insert(session_key(&record.file), index);
    }
    let label = sleep_label();
    records
        .iter()
        .enumerate()
        .map(|(index, record)| {
            if record.closed {
                judge_closed(record, index, &latest, panes, now_ms)
            } else {
                judge_open(record, index, &latest, panes, label.as_ref())
            }
        })
        .collect()
}

fn judge_open(
    record: &SleepRecord,
    index: usize,
    latest: &Latest,
    panes: &[PaneFact],
    label: Option<&Regex>,
) -> SleepCandidate {
    let key = session_key(&record.file);
    let dropped = |reason| SleepCandidate::Dropped {
        pane_id: record.pane.clone(),
        reason,
    };
    if latest.by_pane.get(&record.pane) != Some(&index) || latest.by_file.get(&key) != Some(&index)
    {
        return dropped(SleepDropReason::Superseded);
    }
    if !record.sleeping {
        return dropped(SleepDropReason::ExitRequested);
    }
    let Some(pane) = panes.iter().find(|pane| pane.pane_id == record.pane) else {
        return dropped(SleepDropReason::PaneClosed);
    };
    if pane.agent.is_some() {
        return dropped(SleepDropReason::Awake);
    }
    // The label is the sleep script's own tag and carries the session id. A pane without that
    // label (renamed by hand) still stands when it is the terminal the sleep recorded.
    let captures =
        label.and_then(|label| label.captures(pane.label.as_deref().unwrap_or_default()));
    if let Some(captures) = &captures {
        let sid8 = captures.get(2).map(|m| m.as_str().to_lowercase());
        let tail = key
            .get(key.len().saturating_sub(SID8_LENGTH)..)
            .unwrap_or(&key);
        if sid8.as_deref() != Some(tail) {
            return dropped(SleepDropReason::PaneChanged);
        }
    } else if pane.terminal_id.as_deref() != Some(record.terminal.as_str()) {
        return dropped(SleepDropReason::PaneChanged);
    }
    let open_elsewhere = panes.iter().any(|other| {
        other.pane_id != record.pane
            && other
                .session_file
                .as_deref()
                .is_some_and(|file| session_key(file) == key)
    });
    if open_elsewhere {
        return dropped(SleepDropReason::OpenElsewhere);
    }
    let cwd = if record.cwd.is_empty() {
        pane.cwd.clone()
    } else {
        Some(record.cwd.clone())
    };
    SleepCandidate::Sleeping {
        pane_id: record.pane.clone(),
        session_file: record.file.clone(),
        slept_at: record.requested_at.clone(),
        cwd,
        workspace_id: pane.workspace_id.clone(),
        label_title: captures.and_then(|captures| captures.get(1).map(|m| m.as_str().to_owned())),
        closed: None,
    }
}

/// A session whose pane the sleep closed: its id is `zz:<hash>`, not the old pane id.
fn judge_closed(
    record: &SleepRecord,
    index: usize,
    latest: &Latest,
    panes: &[PaneFact],
    now_ms: i64,
) -> SleepCandidate {
    let key = session_key(&record.file);
    let pane_id = closed_sleep_id(&key);
    let dropped = |reason| SleepCandidate::Dropped {
        pane_id: pane_id.clone(),
        reason,
    };
    if latest.by_file.get(&key) != Some(&index) {
        return dropped(SleepDropReason::Superseded);
    }
    if !record.sleeping {
        return dropped(SleepDropReason::ExitRequested);
    }
    if now_ms - record.requested_ms > CLOSED_SLEEP_MAX_AGE_MS {
        return dropped(SleepDropReason::Expired);
    }
    let open = panes.iter().any(|pane| {
        pane.session_file
            .as_deref()
            .is_some_and(|file| session_key(file) == key)
    });
    if open {
        return dropped(SleepDropReason::Awake);
    }
    SleepCandidate::Sleeping {
        pane_id: pane_id.clone(),
        session_file: record.file.clone(),
        slept_at: record.requested_at.clone(),
        cwd: Some(record.cwd.clone()),
        workspace_id: record.workspace.clone(),
        label_title: record.title.clone(),
        closed: Some(ClosedSleepWake {
            agent: record.agent,
            file: record.file.clone(),
            fresh: record.fresh,
            cwd: record.cwd.clone(),
            workspace_id: record.workspace.clone(),
        }),
    }
}

/// Reads omp-ngu.json, judges it against live panes, and titles the sessions that stand.
/// A missing registry means nothing sleeps; an unreadable one is reported once and read as empty.
pub(crate) struct SleepRegistry {
    file: PathBuf,
    last_problem: Mutex<Option<String>>,
    /// Title per session file, rebuilt on every judge so stale files drop out.
    titles: Mutex<HashMap<String, String>>,
}

impl SleepRegistry {
    pub(crate) fn new(file: PathBuf) -> Self {
        Self {
            file,
            last_problem: Mutex::new(None),
            titles: Mutex::new(HashMap::new()),
        }
    }

    /// Judges every record against the live panes. Never fails.
    pub(crate) async fn judge(&self, panes: &[PaneFact]) -> Vec<SleepJudgement> {
        let now = Utc::now().timestamp_millis();
        let candidates = judge_sleep_records(&self.read_records().await, panes, now);
        let cached = lock(&self.titles).clone();
        let mut titles = HashMap::new();
        let mut judgements = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            let (pane_id, session_file, slept_at, cwd, workspace_id, label_title, closed) =
                match candidate {
                    SleepCandidate::Dropped { pane_id, reason } => {
                        judgements.push(SleepJudgement::Dropped { pane_id, reason });
                        continue;
                    }
                    SleepCandidate::Sleeping {
                        pane_id,
                        session_file,
                        slept_at,
                        cwd,
                        workspace_id,
                        label_title,
                        closed,
                    } => (
                        pane_id,
                        session_file,
                        slept_at,
                        cwd,
                        workspace_id,
                        label_title,
                        closed,
                    ),
                };
            let file_title = match cached.get(&session_file) {
                Some(title) => title.clone(),
                None => read_session_title(Path::new(&session_file)).await,
            };
            titles.insert(session_file.clone(), file_title.clone());
            let title = label_title.unwrap_or_else(|| {
                if file_title.is_empty() {
                    basename_without(Style::NATIVE, &session_file, ".jsonl").to_owned()
                } else {
                    file_title
                }
            });
            judgements.push(SleepJudgement::Sleeping {
                session: SleepingSession {
                    pane_id,
                    title,
                    session_file,
                    slept_at,
                    cwd,
                    workspace_id,
                },
                closed,
            });
        }
        *lock(&self.titles) = titles;
        judgements
    }

    /// The sleeping sessions only, most recently slept first.
    pub(crate) async fn sleeping_sessions(&self, panes: &[PaneFact]) -> Vec<SleepingSession> {
        let mut sessions: Vec<SleepingSession> = self
            .judge(panes)
            .await
            .into_iter()
            .filter_map(|judgement| match judgement {
                SleepJudgement::Sleeping { session, .. } => Some(session),
                SleepJudgement::Dropped { .. } => None,
            })
            .collect();
        sessions.sort_by(|a, b| {
            b.slept_at
                .cmp(&a.slept_at)
                .then_with(|| a.pane_id.cmp(&b.pane_id))
        });
        sessions
    }

    /// Drops the closed-pane records of a session once the board reopened it. Every other
    /// entry is written back as read, unknown fields and key order included. Never fails.
    pub(crate) async fn forget_closed(&self, file: &str) {
        if let Err(problem) = self.try_forget_closed(file).await {
            warn(&format!(
                "Cannot drop the woken session from {}: {problem}",
                self.file.display()
            ));
        }
    }

    async fn try_forget_closed(&self, file: &str) -> Result<(), String> {
        let text = tokio::fs::read_to_string(&self.file)
            .await
            .map_err(|error| error.to_string())?;
        let Ok(entries) = serde_json::from_str::<Vec<Box<RawValue>>>(&text) else {
            // Not an array (or not JSON): nothing of the board's to drop.
            return serde_json::from_str::<Value>(&text)
                .map(|_| ())
                .map_err(|error| error.to_string());
        };
        let kept: Vec<&RawValue> = entries
            .iter()
            .map(AsRef::as_ref)
            .filter(|raw| !is_closed_record_of(raw, file))
            .collect();
        if kept.len() == entries.len() {
            return Ok(());
        }
        tokio::fs::write(&self.file, render_entries(&kept))
            .await
            .map_err(|error| error.to_string())
    }

    async fn read_records(&self) -> Vec<SleepRecord> {
        let text = match tokio::fs::read_to_string(&self.file).await {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // A missing registry is the normal state when nothing sleeps.
                self.note(None);
                return Vec::new();
            }
            Err(_) => {
                self.note(Some(format!(
                    "Cannot read sleep registry {}; treating it as empty.",
                    self.file.display()
                )));
                return Vec::new();
            }
        };
        let (records, problem) = parse_sleep_registry(&text);
        self.note(problem);
        records
    }

    /// Warns once per distinct problem, and forgets it once the registry reads clean again.
    fn note(&self, problem: Option<String>) {
        let mut last = lock(&self.last_problem);
        if problem.is_some()
            && *last != problem
            && let Some(text) = &problem
        {
            warn(text);
        }
        *last = problem;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The link's warnings go to stderr, which the host writes to the board log.
fn warn(message: &str) {
    eprintln!("[pa-services herdr] {message}");
}

fn is_closed_record_of(raw: &RawValue, file: &str) -> bool {
    serde_json::from_str::<Value>(raw.get()).is_ok_and(|entry| {
        field(&entry, "closed") == Some(&Value::Bool(true))
            && str_field(&entry, "file") == Some(file)
    })
}

/// The kept entries as a JSON array, one per line, each exactly as it was read.
fn render_entries(entries: &[&RawValue]) -> String {
    if entries.is_empty() {
        return "[]\n".to_owned();
    }
    let body: Vec<&str> = entries.iter().map(|raw| raw.get()).collect();
    format!("[\n  {}\n]\n", body.join(",\n  "))
}

/// Title of a session from the top of its file; empty when unreadable or untitled.
async fn read_session_title(file: &Path) -> String {
    let Ok(handle) = tokio::fs::File::open(file).await else {
        return String::new();
    };
    let mut head = Vec::new();
    if handle
        .take(TITLE_HEAD_BYTES)
        .read_to_end(&mut head)
        .await
        .is_err()
    {
        return String::new();
    }
    session_title_from_head(&String::from_utf8_lossy(&head))
}

/// Title line first; the first user prompt when the file has no usable title.
pub(crate) fn session_title_from_head(head: &str) -> String {
    let mut prompt = String::new();
    for line in head.split('\n') {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            // The head read can end mid-line, so a line that fails to parse is not usable.
            continue;
        };
        match str_field(&entry, "type") {
            Some("title") => {
                let title = str_field(&entry, "title").map_or_default(sanitize_title);
                if !title.is_empty() {
                    return title;
                }
            }
            Some("message") if prompt.is_empty() => {
                prompt = sanitize_title(&first_user_text(field(&entry, "message")));
            }
            _ => {}
        }
    }
    prompt
}

fn first_user_text(message: Option<&Value>) -> String {
    let Some(message) = message else {
        return String::new();
    };
    if str_field(message, "role") != Some("user") {
        return String::new();
    }
    match field(message, "content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|block| str_field(block, "type") == Some("text"))
            .find_map(|block| str_field(block, "text"))
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    }
}

/// Keeps letters, digits, spaces and `.,:;()/_+-`, at most 80 characters; under 3 is no title.
fn sanitize_title(text: &str) -> String {
    let (Some(space), Some(drop)) = (TITLE_SPACE.as_ref(), TITLE_DROP.as_ref()) else {
        return String::new();
    };
    let spaced = space.replace_all(text, " ");
    let kept = drop.replace_all(&spaced, "");
    let title: String = kept.trim().chars().take(TITLE_MAX_CHARS).collect();
    let title = title.trim().to_owned();
    if title.encode_utf16().count() < TITLE_MIN_CHARS {
        String::new()
    } else {
        title
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "C:/omp/sessions/2026-01-01_1f2e3d4c-5b6a-4978-8a9b-000087572576.jsonl";

    fn record(extra: &str) -> String {
        format!(
            r#"[{{"pane":"wD:p4","terminal":"term_slept","file":"{FILE}","cwd":"V:/D","phase":"sleeping","ts":"2026-01-01T00:00:00Z"{extra}}}]"#
        )
    }

    fn pane(label: &str) -> PaneFact {
        PaneFact {
            pane_id: "wD:p4".to_owned(),
            workspace_id: Some("wD".to_owned()),
            terminal_id: Some("term_slept".to_owned()),
            label: Some(label.to_owned()),
            ..PaneFact::default()
        }
    }

    #[test]
    fn a_labelled_sleeping_pane_should_stand_with_its_task_title() {
        let (records, problem) = parse_sleep_registry(&record(""));
        assert!(problem.is_none());
        let judged = judge_sleep_records(&records, &[pane("zz omp: Refactor modal #87572576")], 0);
        assert!(matches!(
            &judged[0],
            SleepCandidate::Sleeping { label_title: Some(title), slept_at, .. }
                if title == "Refactor modal" && slept_at == "2026-01-01T00:00:00.000Z"
        ));
    }

    #[test]
    fn a_label_naming_another_session_should_drop_as_pane_changed() {
        let (records, _) = parse_sleep_registry(&record(""));
        let judged = judge_sleep_records(&records, &[pane("zz omp #00000000")], 0);
        assert_eq!(
            judged[0],
            SleepCandidate::Dropped {
                pane_id: "wD:p4".to_owned(),
                reason: SleepDropReason::PaneChanged
            }
        );
    }

    #[test]
    fn an_old_closed_sleep_should_expire() {
        let (records, _) = parse_sleep_registry(&record(r#","closed":true"#));
        let week = CLOSED_SLEEP_MAX_AGE_MS + 1;
        let start = parse_time("2026-01-01T00:00:00Z").unwrap_or_default();
        let judged = judge_sleep_records(&records, &[], start + week);
        assert!(matches!(
            judged[0],
            SleepCandidate::Dropped {
                reason: SleepDropReason::Expired,
                ..
            }
        ));
    }

    #[test]
    fn unusable_entries_should_be_counted_in_the_problem() {
        let (records, problem) = parse_sleep_registry(r#"[{"pane":"bad"}, 1]"#);
        assert_eq!(
            (records.len(), problem.as_deref()),
            (0, Some("Sleep registry: skipped 2 unusable entries."))
        );
    }

    #[test]
    fn closed_sleep_id_should_hash_the_whole_session_key() {
        // Same as closedSleepId in sleepingSessions.ts.
        assert_eq!(
            closed_sleep_id("1f2e3d4c-5b6a-4978-8a9b-000087572576"),
            format!(
                "zz:{}",
                &sha_hex("1f2e3d4c-5b6a-4978-8a9b-000087572576")[..16]
            )
        );
    }

    fn sha_hex(text: &str) -> String {
        hex(&Sha256::digest(text.as_bytes()))
    }

    #[test]
    fn a_session_title_should_prefer_the_title_line() {
        let head = "{\"type\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"sửa lỗi\"}}\n{\"type\":\"title\",\"title\":\"Refactor <modal>!\"}\n";
        assert_eq!(session_title_from_head(head), "Refactor modal");
    }

    #[test]
    fn a_session_title_should_fall_back_to_the_first_prompt() {
        let head = "{\"type\":\"message\",\"message\":{\"role\":\"user\",\"content\":[{\"type\":\"text\",\"text\":\"  sửa\\n lỗi  \"}]}}\n";
        assert_eq!(session_title_from_head(head), "sửa lỗi");
    }

    #[test]
    fn kept_entries_should_be_written_as_read() {
        let raw: Vec<Box<RawValue>> =
            serde_json::from_str(r#"[{"z":1,"a":2},{"closed":true,"file":"f"}]"#).unwrap();
        let kept: Vec<&RawValue> = raw
            .iter()
            .map(AsRef::as_ref)
            .filter(|raw| !is_closed_record_of(raw, "f"))
            .collect();
        assert_eq!(render_entries(&kept), "[\n  {\"z\":1,\"a\":2}\n]\n");
    }

    // sanitize_title must match sanitizeTitle in sleepingSessions.ts (JS \s, \p{L}, \p{N}).
    #[test]
    fn a_title_should_drop_a_circled_letter_as_js_does() {
        assert_eq!(sanitize_title("\u{24b6}bc def"), "bc def");
    }

    #[test]
    fn a_title_should_drop_a_thai_vowel_sign_as_js_does() {
        assert_eq!(
            sanitize_title("\u{0e01}\u{0e34}\u{0e19} abc"),
            "\u{0e01}\u{0e19} abc"
        );
    }

    #[test]
    fn a_title_should_drop_nel_rather_than_read_it_as_space() {
        assert_eq!(sanitize_title("ab\u{0085}cd"), "abcd");
    }

    #[test]
    fn a_title_should_read_a_bom_as_space() {
        assert_eq!(sanitize_title("ab\u{feff}cd"), "ab cd");
    }
}
