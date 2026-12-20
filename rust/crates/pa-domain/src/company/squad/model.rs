//! Port of the stored shape and small rules of `server/src/company/squad/squadModel.ts`: limits, a
//! run as it is kept and as the wire carries it, its history, and the squad file's read-back.
//!
//! The file is written in the order Node reads it back (`parseSquadFile`): a run's optional fields
//! after its required ones, a row's reason and acceptance last, and `compact`/`closed` only when
//! true, so the bytes Rust writes are the bytes Node's read-back of its own file prints.

use pa_protocol::messages::{
    CompanyRole, OmpAgentInfo, SquadDependency, SquadDependencyKind, SquadEvent, SquadEventKind,
    SquadProgress, SquadProposal, SquadProposalStatus, SquadRow, SquadRun, SquadRunStatus,
    WorkItemAssignee,
};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::company::work_items::graph::{WORK_ITEM_PRIORITY_DEFAULT, is_work_item_priority};
use crate::company::work_items::js::{clip, js_trim, json_integer, parse_date};
use crate::company::work_items::model::{
    assignee_key, is_uuid, is_work_item_assignee, normalize_areas, normalize_assignee,
};

/// Most assignments one leader reply may propose.
pub const SQUAD_MAX_ROWS: usize = 8;
/// Leader turns one run may spend. The turn after the last one stops the run with a notice.
pub const SQUAD_MAX_TURNS: i64 = 10;
/// Runs kept per folder. Finished runs go first, the least recently changed first.
pub const SQUAD_RUNS_KEEP: usize = 50;
/// Events kept per run; the oldest fall off the front.
pub const SQUAD_HISTORY_MAX: usize = 60;
/// Longest message on one history event, in characters.
pub const SQUAD_EVENT_MAX_CHARS: usize = 2000;
/// Longest leader note, in characters, as the contract allows.
pub const SQUAD_NOTE_MAX_CHARS: usize = 2000;
/// Longest note of a compact run's leader.
pub const SQUAD_COMPACT_NOTE_MAX_CHARS: usize = 4000;
/// Longest reason on one proposed row, in characters.
pub const SQUAD_REASON_MAX_CHARS: usize = 500;
/// Longest item text or review text the leader sees, in characters.
pub const SQUAD_CONTEXT_TEXT_MAX_CHARS: usize = 400;
/// Longest result of an item the leader sees, in characters.
pub const SQUAD_CONTEXT_RESULT_MAX_CHARS: usize = 1500;
/// Longest title, repo, or branch of a team member the leader sees, in characters.
pub const SQUAD_CONTEXT_MEMBER_MAX_CHARS: usize = 200;
/// Work items the leader sees per turn; the oldest drop first.
pub const SQUAD_CONTEXT_ITEMS_MAX: usize = 40;
/// Events of the run the leader sees per turn; the oldest drop first.
pub const SQUAD_CONTEXT_EVENTS_MAX: usize = 20;
/// Most extra turns a compact run's replies may grant.
pub const SQUAD_EXTRA_TURNS_MAX: i64 = 5;

/// A refusal in the board's words, or the value.
pub type Checked<T> = Result<T, String>;

/// Whether a team member is a herdr pane or an omp session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemberKind {
    /// A herdr pane.
    Herdr,
    /// An omp session.
    Session,
}

/// A herdr pane or an omp session the leader may assign to, as the leader sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadMember {
    /// The id the leader writes: `herdr:<paneId>` or `session:<sessionId>`.
    #[serde(rename = "ref")]
    pub reference: String,
    /// Which kind it is.
    pub kind: MemberKind,
    /// Who it goes to.
    pub assignee: WorkItemAssignee,
    /// The name the leader reads.
    pub label: String,
    /// Its status as reported.
    pub status: String,
    /// The repo it works in; none means the folder root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// Its git branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Its working directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The user's role note for this agent, or '' when there is none.
    pub role: String,
    /// Items of this folder still waiting for or holding this agent.
    pub queued: i64,
    /// The #n of the item this member is running now, or waiting on the user for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_item: Option<i64>,
}

/// How a finished item reaches the leader: waiting for judgment, judged done, or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SquadReviewOutcome {
    /// Waiting for judgment.
    Review,
    /// Judged done.
    Done,
    /// Failed.
    Failed,
}

/// A finished work item the leader has not yet read (fields in read-back order).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SquadReview {
    /// The work item id.
    pub item_id: String,
    /// When the item settled; with `item_id` it identifies this review.
    pub at: String,
    /// How the item finished.
    pub outcome: SquadReviewOutcome,
    /// What the row or item asks for.
    pub text: String,
    /// The result, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// Its "done when" line, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// Overlaps of the item's checkout, such as "#3, checkout chính"; the leader plans the merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts: Option<String>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_false(flag: &bool) -> bool {
    !*flag
}

/// One squad run as it is kept and written. The wire shape is [`to_wire_run`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSquadRun {
    /// The id.
    pub id: String,
    /// The request text.
    pub request: String,
    /// Its status as reported.
    pub status: SquadRunStatus,
    /// Turns spent.
    pub turns: i64,
    /// Every proposal, oldest first. The newest one is the run's current proposal.
    #[serde(serialize_with = "file_proposals")]
    pub proposals: Vec<SquadProposal>,
    /// Finished items the next leader turn reads. A turn removes only the ones it read.
    pub pending_reviews: Vec<SquadReview>,
    /// The run's events, oldest first.
    pub history: Vec<SquadEvent>,
    /// When it was created.
    pub created_at: String,
    /// When it last changed.
    pub updated_at: String,
    /// The finished work item this run asks the leader about, when it started from one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_work_item_id: Option<String>,
    /// Whether the run captured compact-squad behavior when it started.
    #[serde(skip_serializing_if = "is_false")]
    pub compact: bool,
    /// Whether the user has closed a completed compact run.
    #[serde(skip_serializing_if = "is_false")]
    pub closed: bool,
    /// Additional turns granted after a user reply, capped at five.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_turns: Option<i64>,
    /// The leader's note for the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why the last turn failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl StoredSquadRun {
    /// The turns this run may spend: the cap plus what the user's replies granted.
    #[must_use]
    pub fn max_turns(&self) -> i64 {
        SQUAD_MAX_TURNS + self.extra_turns.unwrap_or(0)
    }
}

/// A proposal as the file keeps it (read-back order of `parseStoredProposal`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileProposal<'a> {
    id: &'a str,
    turn: i64,
    note: &'a str,
    rows: Vec<FileRow<'a>>,
    warnings: &'a [String],
    status: SquadProposalStatus,
    created_at: &'a str,
}

/// A row as the file keeps it (read-back order of `parseRow`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileRow<'a> {
    text: &'a str,
    assignee: &'a WorkItemAssignee,
    priority: i64,
    depends_on: &'a [SquadDependency],
    #[serde(skip_serializing_if = "Option::is_none")]
    repo: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<CompanyRole>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    areas: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    acceptance: Option<&'a str>,
}

fn file_proposals<S: Serializer>(proposals: &[SquadProposal], out: S) -> Result<S::Ok, S::Error> {
    let file: Vec<FileProposal<'_>> = proposals
        .iter()
        .map(|proposal| FileProposal {
            id: &proposal.id,
            turn: proposal.turn,
            note: &proposal.note,
            rows: proposal.rows.iter().map(file_row).collect(),
            warnings: &proposal.warnings,
            status: proposal.status,
            created_at: &proposal.created_at,
        })
        .collect();
    file.serialize(out)
}

fn file_row(row: &SquadRow) -> FileRow<'_> {
    FileRow {
        text: &row.text,
        assignee: &row.assignee,
        priority: row.priority,
        depends_on: &row.depends_on,
        repo: row.repo.as_deref(),
        role: row.role,
        agent: row.agent.as_deref(),
        areas: row.areas.as_deref(),
        reason: row.reason.as_deref(),
        acceptance: row.acceptance.as_deref(),
    }
}

/// The whole squad file for one folder (`version` is always 1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SquadFile {
    /// Always 1.
    pub version: u8,
    /// Bumped at every commit.
    pub revision: i64,
    /// Every run kept.
    pub runs: Vec<StoredSquadRun>,
}

impl Default for SquadFile {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 0,
            runs: Vec::new(),
        }
    }
}

/// What the squad file parsed to. `corrupt` means the file existed but was not usable.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSquadFile {
    /// The file.
    pub file: SquadFile,
    /// Runs dropped because they failed validation.
    pub dropped: usize,
    /// Whether the file was unusable.
    pub corrupt: bool,
}

/// The folder's repos and omp agents a row may name, as the work item service reads them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SquadCatalog {
    /// The folder's repo paths.
    pub repos: Vec<String>,
    /// The omp agents a row may name.
    pub agents: Vec<OmpAgentInfo>,
}

const RUN_STATUSES: [(&str, SquadRunStatus); 7] = [
    ("planning", SquadRunStatus::Planning),
    ("proposed", SquadRunStatus::Proposed),
    ("working", SquadRunStatus::Working),
    ("done", SquadRunStatus::Done),
    ("dismissed", SquadRunStatus::Dismissed),
    ("failed", SquadRunStatus::Failed),
    ("stopped", SquadRunStatus::Stopped),
];
const PROPOSAL_STATUSES: [(&str, SquadProposalStatus); 3] = [
    ("pending", SquadProposalStatus::Pending),
    ("approved", SquadProposalStatus::Approved),
    ("dismissed", SquadProposalStatus::Dismissed),
];
const EVENT_KINDS: [(&str, SquadEventKind); 9] = [
    ("request", SquadEventKind::Request),
    ("turn", SquadEventKind::Turn),
    ("proposal", SquadEventKind::Proposal),
    ("approved", SquadEventKind::Approved),
    ("review", SquadEventKind::Review),
    ("done", SquadEventKind::Done),
    ("dismissed", SquadEventKind::Dismissed),
    ("failed", SquadEventKind::Failed),
    ("stopped", SquadEventKind::Stopped),
];
const ITEM_ROLES: [(&str, CompanyRole); 5] = [
    ("advisor", CompanyRole::Advisor),
    ("worker", CompanyRole::Worker),
    ("qa", CompanyRole::Qa),
    ("judge", CompanyRole::Judge),
    ("chat", CompanyRole::Chat),
];

fn named<T: Copy>(table: &[(&str, T)], value: &Value) -> Option<T> {
    let name = value.as_str()?;
    table
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
}

/// `isItemRole`: a company role other than director.
#[must_use]
pub fn item_role(value: &Value) -> Option<CompanyRole> {
    named(&ITEM_ROLES, value)
}

/// Builds one history event. `message` is clipped and omitted when absent.
#[must_use]
pub fn squad_event(
    at: &str,
    kind: SquadEventKind,
    message: Option<&str>,
    max_chars: usize,
) -> SquadEvent {
    SquadEvent {
        at: at.to_owned(),
        kind,
        message: message.map(|message| clip(message, max_chars)),
    }
}

/// Adds an event, drops the oldest past the cap, and moves the run's last change to the event.
pub fn append_event(run: &mut StoredSquadRun, event: SquadEvent) {
    run.updated_at.clone_from(&event.at);
    run.history.push(event);
    if run.history.len() > SQUAD_HISTORY_MAX {
        let excess = run.history.len() - SQUAD_HISTORY_MAX;
        run.history.drain(..excess);
    }
}

/// Stable key for one review: the same item can reach review again, or be overlapped again.
#[must_use]
pub fn review_key(item_id: &str, at: &str, conflicts: Option<&str>) -> String {
    format!("{item_id}@{at}@{}", conflicts.unwrap_or(""))
}

/// The assignee's id as the leader writes it.
#[must_use]
pub fn assignee_ref(assignee: &WorkItemAssignee) -> String {
    assignee_key(assignee)
}

/// Whether a work item status still waits for or holds work, so the leader may wait for it.
#[must_use]
pub fn is_open_item_status(status: &str) -> bool {
    matches!(status, "queued" | "running" | "needs_input" | "review")
}

/// The request a run starts with from a finished item: its text, its "done when" line, its result.
#[must_use]
pub fn request_from_item(text: &str, acceptance: Option<&str>, result: Option<&str>) -> String {
    let mut parts = vec![js_trim(text).to_owned()];
    let acceptance = js_trim(acceptance.unwrap_or(""));
    if !acceptance.is_empty() {
        parts.push(format!("Xong khi: {acceptance}"));
    }
    let result = js_trim(result.unwrap_or(""));
    if !result.is_empty() {
        parts.push(format!(
            "Kết quả:\n{}",
            clip(result, SQUAD_CONTEXT_RESULT_MAX_CHARS)
        ));
    }
    parts.join("\n\n")
}

/// Counts the items the run's approved proposals created, and how many of them are done.
/// `items` yields each item's `(squadRunId, status)`.
pub fn squad_progress<'a>(
    run: &StoredSquadRun,
    items: impl IntoIterator<Item = (Option<&'a str>, &'a str)>,
) -> SquadProgress {
    let approved = approved_proposals(run);
    let (mut done, mut total) = (0, 0);
    for (run_id, status) in items {
        if run_id.is_some_and(|id| approved.contains(&id)) {
            total += 1;
            if status == "done" {
                done += 1;
            }
        }
    }
    SquadProgress { done, total }
}

/// The ids of the run's approved proposals.
#[must_use]
pub fn approved_proposals(run: &StoredSquadRun) -> Vec<&str> {
    run.proposals
        .iter()
        .filter(|proposal| proposal.status == SquadProposalStatus::Approved)
        .map(|proposal| proposal.id.as_str())
        .collect()
}

/// The wire shape of a run: the newest proposal only, with its progress.
#[must_use]
pub fn to_wire_run(run: &StoredSquadRun, progress: SquadProgress) -> SquadRun {
    SquadRun {
        id: run.id.clone(),
        request: run.request.clone(),
        status: run.status,
        turns: run.turns,
        max_turns: run.max_turns(),
        proposal: run.proposals.last().cloned(),
        progress,
        note: run.note.clone(),
        compact: Some(run.compact),
        closed: run.closed.then_some(true),
        proposal_ids: run.compact.then(|| {
            run.proposals
                .iter()
                .map(|proposal| proposal.id.clone())
                .collect()
        }),
        error: run.error.clone(),
        history: run.history.clone(),
        created_at: run.created_at.clone(),
        updated_at: run.updated_at.clone(),
    }
}

/// The text a save writes: `JSON.stringify(file, null, 2)` of the read-back form.
#[must_use]
pub fn squad_file_text(file: &SquadFile) -> String {
    serde_json::to_string_pretty(file).unwrap_or_default()
}

/// Parses the file's text; `None` means the file does not exist. Text that is not JSON is
/// corrupt.
#[must_use]
pub fn parse_squad_text(text: Option<&str>) -> ParsedSquadFile {
    let Some(text) = text else {
        return parse_squad_file(None);
    };
    match serde_json::from_str::<Value>(text) {
        Ok(raw) => parse_squad_file(Some(&raw)),
        Err(_) => parse_squad_file(Some(&Value::String(text.to_owned()))),
    }
}

/// Parses the squad file. A value that is not a squad file at all is corrupt; bad runs are dropped.
#[must_use]
pub fn parse_squad_file(raw: Option<&Value>) -> ParsedSquadFile {
    let raw = match raw {
        None | Some(Value::Null) => {
            return ParsedSquadFile {
                file: SquadFile::default(),
                dropped: 0,
                corrupt: false,
            };
        }
        Some(raw) => raw,
    };
    let corrupt = ParsedSquadFile {
        file: SquadFile::default(),
        dropped: 0,
        corrupt: true,
    };
    let Some(map) = raw.as_object() else {
        return corrupt;
    };
    let version = map.get("version").and_then(json_integer);
    let revision = map.get("revision").and_then(count);
    let (Some(1), Some(revision), Some(Value::Array(entries))) =
        (version, revision, map.get("runs"))
    else {
        return corrupt;
    };
    let mut runs = Vec::new();
    let mut dropped = 0;
    for entry in entries {
        match parse_stored_run(entry) {
            Some(run) => runs.push(run),
            None => dropped += 1,
        }
    }
    ParsedSquadFile {
        file: SquadFile {
            version: 1,
            revision,
            runs,
        },
        dropped,
        corrupt: false,
    }
}

/// `isCount`: a whole number of zero or more.
fn count(value: &Value) -> Option<i64> {
    json_integer(value).filter(|count| *count >= 0)
}

/// `isTimestamp`: a string `Date.parse` reads.
fn timestamp(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    parse_date(text).map(|_| text.to_owned())
}

fn uuid(value: Option<&Value>) -> Option<String> {
    value?.as_str().filter(|id| is_uuid(id)).map(str::to_owned)
}

/// An optional string field: `Ok(None)` when absent, an error when present but not a string.
fn optional_text(map: &Map<String, Value>, key: &str) -> Result<Option<String>, ()> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(()),
    }
}

/// Parses every entry of an array; `None` when the value is not an array or any entry fails.
fn parse_all<T>(value: Option<&Value>, parse: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    value?.as_array()?.iter().map(parse).collect()
}

fn parse_stored_run(value: &Value) -> Option<StoredSquadRun> {
    let map = value.as_object()?;
    let proposals = parse_all(map.get("proposals"), parse_stored_proposal)?;
    let pending_reviews = parse_all(map.get("pendingReviews"), parse_review)?;
    let history = parse_all(map.get("history"), parse_event)?;
    let id = uuid(map.get("id"))?;
    let request = map.get("request")?.as_str()?;
    if js_trim(request).is_empty() {
        return None;
    }
    let status = named(&RUN_STATUSES, map.get("status")?)?;
    let turns = count(map.get("turns")?)?;
    let created_at = timestamp(map.get("createdAt"))?;
    let updated_at = timestamp(map.get("updatedAt"))?;
    let note = optional_text(map, "note").ok()?;
    let error = optional_text(map, "error").ok()?;
    let from_work_item_id = match map.get("fromWorkItemId") {
        None => None,
        some => Some(uuid(some)?),
    };
    let flag = |key: &str| match map.get(key) {
        None => Some(false),
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => None,
    };
    let compact = flag("compact")?;
    let closed = flag("closed")?;
    let extra_turns = match map.get("extraTurns") {
        None => None,
        Some(value) => Some(count(value).filter(|turns| *turns <= SQUAD_EXTRA_TURNS_MAX)?),
    };
    Some(StoredSquadRun {
        id,
        request: request.to_owned(),
        status,
        turns,
        proposals,
        pending_reviews,
        history,
        created_at,
        updated_at,
        from_work_item_id,
        compact,
        closed,
        extra_turns,
        note,
        error,
    })
}

fn parse_stored_proposal(value: &Value) -> Option<SquadProposal> {
    let map = value.as_object()?;
    let rows = parse_all(map.get("rows"), parse_row)?;
    let id = uuid(map.get("id"))?;
    let turn = json_integer(map.get("turn")?).filter(|turn| *turn >= 1)?;
    let note = map.get("note")?.as_str()?.to_owned();
    if rows.is_empty() || rows.len() > SQUAD_MAX_ROWS {
        return None;
    }
    let status = named(&PROPOSAL_STATUSES, map.get("status")?)?;
    let created_at = timestamp(map.get("createdAt"))?;
    let warnings = match map.get("warnings") {
        None => Vec::new(),
        some => parse_all(some, |entry| entry.as_str().map(str::to_owned))?,
    };
    Some(SquadProposal {
        id,
        turn,
        note,
        rows,
        warnings,
        status,
        created_at,
    })
}

fn parse_row(value: &Value) -> Option<SquadRow> {
    let map = value.as_object()?;
    let text = map.get("text")?.as_str()?;
    if js_trim(text).is_empty() {
        return None;
    }
    let assignee = parse_assignee(map.get("assignee")?)?;
    let reason = optional_text(map, "reason").ok()?;
    let priority = match map.get("priority") {
        None => WORK_ITEM_PRIORITY_DEFAULT,
        Some(value) if is_work_item_priority(value) => json_integer(value)?,
        Some(_) => return None,
    };
    let acceptance = optional_text(map, "acceptance").ok()?;
    let fields = parse_stored_fields(map)?;
    let depends_on = match map.get("dependsOn") {
        None => Vec::new(),
        some => parse_all(some, parse_dependency_ref)?,
    };
    Some(SquadRow {
        text: text.to_owned(),
        assignee,
        reason,
        priority,
        acceptance,
        depends_on,
        repo: fields.repo,
        role: fields.role,
        agent: fields.agent,
        areas: fields.areas,
    })
}

/// A valid assignee value, normalized.
#[must_use]
pub fn parse_assignee(value: &Value) -> Option<WorkItemAssignee> {
    if !is_work_item_assignee(value) {
        return None;
    }
    let assignee: WorkItemAssignee = serde_json::from_value(serde_json::json!({
        "kind": value.get("kind")?,
        "paneId": value.get("paneId").and_then(Value::as_str),
        "sessionId": value.get("sessionId").and_then(Value::as_str),
    }))
    .ok()?;
    Some(normalize_assignee(&assignee))
}

/// The optional fields a row names: its repo, role, omp agent, and code areas.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RowFields {
    /// The repo it works in; none means the folder root.
    pub repo: Option<String>,
    /// The company role it runs as, when one is named.
    pub role: Option<CompanyRole>,
    /// The omp agent it runs under; none means the default worker.
    pub agent: Option<String>,
    /// The lowercase code areas it edits.
    pub areas: Option<Vec<String>>,
}

fn parse_stored_fields(map: &Map<String, Value>) -> Option<RowFields> {
    let non_blank = |key: &str| match map.get(key) {
        None => Some(None),
        Some(Value::String(text)) if !js_trim(text).is_empty() => Some(Some(text.clone())),
        Some(_) => None,
    };
    let repo = non_blank("repo")?;
    let agent = non_blank("agent")?;
    let role = match map.get("role") {
        None => None,
        Some(value) => Some(item_role(value)?),
    };
    let areas = match map.get("areas") {
        None => Vec::new(),
        Some(Value::Array(values)) => normalize_areas(values.iter().filter_map(Value::as_str)),
        Some(_) => return None,
    };
    Some(RowFields {
        repo,
        role,
        agent,
        areas: (!areas.is_empty()).then_some(areas),
    })
}

/// A dependency as the saved file or the board holds it: `{kind:'row', row}` or `{kind:'item', sequence}`.
#[must_use]
pub fn parse_dependency_ref(value: &Value) -> Option<SquadDependency> {
    let map = value.as_object()?;
    let row = map.get("row");
    let sequence = map.get("sequence");
    match map.get("kind")?.as_str()? {
        "row" if sequence.is_none() => Some(row_ref(json_integer(row?)?)),
        "item" if row.is_none() => Some(item_ref(json_integer(sequence?)?)),
        _ => None,
    }
}

/// A wait on another row of the same proposal, by its 0-based index.
#[must_use]
pub fn row_ref(row: i64) -> SquadDependency {
    SquadDependency {
        kind: SquadDependencyKind::Row,
        row: Some(row),
        sequence: None,
    }
}

/// A wait on an open work item, by its #n.
#[must_use]
pub fn item_ref(sequence: i64) -> SquadDependency {
    SquadDependency {
        kind: SquadDependencyKind::Item,
        row: None,
        sequence: Some(sequence),
    }
}

fn parse_review(value: &Value) -> Option<SquadReview> {
    let map = value.as_object()?;
    let item_id = uuid(map.get("itemId"))?;
    let at = timestamp(map.get("at"))?;
    let text = map.get("text")?.as_str()?.to_owned();
    let result = optional_text(map, "result").ok()?;
    let acceptance = optional_text(map, "acceptance").ok()?;
    let conflicts = optional_text(map, "conflicts").ok()?;
    let outcome = match map.get("outcome") {
        None => SquadReviewOutcome::Review,
        Some(value) => serde_json::from_value(value.clone()).ok()?,
    };
    Some(SquadReview {
        item_id,
        at,
        outcome,
        text,
        result,
        acceptance,
        conflicts,
    })
}

fn parse_event(value: &Value) -> Option<SquadEvent> {
    let map = value.as_object()?;
    let at = timestamp(map.get("at"))?;
    let kind = named(&EVENT_KINDS, map.get("kind")?)?;
    let message = optional_text(map, "message").ok()?;
    Some(SquadEvent { at, kind, message })
}
