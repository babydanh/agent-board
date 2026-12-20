//! Port of `server/src/company/workItems/workItemModel.ts` (tests:
//! `server/__tests__/workItemModel.test.ts`, ported in `model_tests.rs`): the pure rules behind
//! manual assignment, the stored item, and the `work-items.json` file. It decides what a status may
//! become, validates what arrives from the wire or from disk, and words the reasons the board shows.
//!
//! TC-WORKITEMS-FILES-01: `parse_work_items_file` keeps, drops, clips and defaults exactly what Node's
//! `parseWorkItemsFile` does, and `serialize_work_items_file` writes the text Node's
//! `JSON.stringify(file, null, 2)` writes for a parsed file: the same fields, in Node's order, with
//! the fields Node omits left out.

use std::collections::{HashMap, HashSet};

use pa_protocol::messages::{
    AgentRole, CompanyRole, HerdrAgentStatus, SquadSettings, SquadSettingsClaudePermission,
    SquadSettingsEngineJudge, SquadSettingsEngineLeader, SquadSettingsEngineWorker, WorkItem,
    WorkItemAgyRun, WorkItemAgyRunMode, WorkItemAssignee, WorkItemAssigneeKind, WorkItemClaudeRun,
    WorkItemClaudeRunMode, WorkItemCloud, WorkItemDelivery, WorkItemEvent, WorkItemEventKind,
    WorkItemJudge, WorkItemJudgeStatus, WorkItemJudgeVerdict, WorkItemStatus, WorkItemVerdict,
    WorkItemWorktree,
};
use serde_json::{Map, Value};

use super::catalog::is_valid_agent_name;
use super::cloud::{cloud_state_name, parse_work_item_cloud};
use super::delivery::{parse_delivery, stage_name};
use super::dispatch_prompt::{DispatchPromptParts, compose_dispatch_prompt};
use super::graph::{
    WORK_ITEM_ACCEPTANCE_MAX_CHARS, WORK_ITEM_DEPENDS_MAX, WORK_ITEM_PRIORITY_DEFAULT, closes_loop,
    is_work_item_priority,
};
use super::js::{
    JsonOut, clip, is_iso_string, js_trim, json_integer, json_number, stringify, utf16_len,
};
use super::scheduler::{role_from_name, role_name};
use super::settings::{parse_squad_settings, squad_settings_default};

/// Longest prompt a work item may carry: the same bytes herdr accepts for one pane prompt.
pub const WORK_ITEM_TEXT_MAX_BYTES: usize = 32 * 1024;
/// Longest role note, in characters, as the contract allows.
pub const ROLE_DESCRIPTION_MAX_CHARS: usize = 1000;
/// Longest result kept on an item, in characters.
pub const WORK_ITEM_RESULT_MAX_CHARS: usize = 8192;
/// Longest reason shown on an item, in characters.
pub const WORK_ITEM_REASON_MAX_CHARS: usize = 2000;
/// Longest message on one history event, in characters.
pub const WORK_ITEM_EVENT_MAX_CHARS: usize = 2000;
/// History events kept per item; the oldest fall off the front.
pub const WORK_ITEM_HISTORY_MAX: usize = 100;
/// Finished items (done or failed) kept per folder; the least recently changed go first.
pub const WORK_ITEM_FINISHED_KEEP: usize = 200;
/// How long a dispatched item may sit with an agent that never looked busy before it counts as finished.
pub const WORK_ITEM_GRACE_MS: u64 = 10_000;
/// How long a herdr item waits for a reply other than the one it had when it was sent.
pub const WORK_ITEM_STALE_REPLY_MS: u64 = 5 * 60_000;
/// How long a herdr agent may sit idle after a send before the item counts as done, when never seen busy.
pub const WORK_ITEM_HERDR_START_MS: u64 = 3 * 60_000;
/// How long a queued item waits before the board tries it again after a full pool or a failed worktree.
pub const WORK_ITEM_HOLD_RETRY_MS: u64 = 10_000;
/// Longest detail text a blocker carries, as the contract allows.
pub const WORK_ITEM_BLOCKER_DETAIL_MAX_CHARS: usize = 300;
/// Non-empty screen lines kept as an item's result.
pub const WORK_ITEM_RESULT_LINES: usize = 12;
/// Most code areas one work item may lock.
pub const WORK_ITEM_AREAS_MAX: usize = 8;
/// Longest code-area name, in characters.
pub const WORK_ITEM_AREA_MAX_CHARS: usize = 120;
/// Longest repo path a work item may name, in characters.
pub const WORK_ITEM_REPO_MAX_CHARS: usize = 4096;
/// Squad-opened session ids kept per folder; the oldest fall off the front.
pub const SQUAD_SESSIONS_KEPT: usize = 200;
/// The verdicts a judge may return.
pub const JUDGE_VERDICTS: [WorkItemJudgeVerdict; 3] = [
    WorkItemJudgeVerdict::Pass,
    WorkItemJudgeVerdict::Fail,
    WorkItemJudgeVerdict::NeedEvidence,
];
/// The states a judge record may be in, as the board shows them.
pub const JUDGE_STATUSES: [WorkItemJudgeStatus; 5] = [
    WorkItemJudgeStatus::Running,
    WorkItemJudgeStatus::Waiting,
    WorkItemJudgeStatus::Verdict,
    WorkItemJudgeStatus::Interrupted,
    WorkItemJudgeStatus::Error,
];
/// Judge-driven follow-ups one item may get; the verdict after the last one needs the user.
pub const JUDGE_MAX_FOLLOW_UPS: i64 = 2;
/// Longest judge reason kept on an item, in characters.
pub const JUDGE_REASON_MAX_CHARS: usize = 2000;
/// Longest judge error kept on an item, in characters.
pub const JUDGE_ERROR_MAX_CHARS: usize = 300;

/// `WORK_ITEM_REASON`: Vietnamese reasons the board shows. The server owns the wording.
pub mod reason {
    /// Waiting for a free agent.
    pub const QUEUED: &str = "Chờ agent rảnh để nhận việc.";
    /// A herdr agent waits on the user.
    pub const NEEDS_INPUT_HERDR: &str = "Agent đang chờ bạn trả lời trong herdr.";
    /// An omp session waits on the user.
    pub const NEEDS_INPUT_SESSION: &str = "Phiên omp đang chờ bạn trả lời.";
    /// The agent stopped; the user reviews.
    pub const REVIEW: &str = "Agent đã dừng. Xem kết quả rồi bấm Xong hoặc Gửi tiếp.";
    /// The herdr agent is gone.
    pub const HERDR_GONE: &str = "Agent không còn trong herdr.";
    /// The omp session is gone.
    pub const SESSION_GONE: &str = "Phiên omp không còn trên bảng.";
    /// The user marked the item failed.
    pub const MARKED_FAILED: &str = "Bạn đánh dấu việc này hỏng.";
    /// A new omp session could not be opened.
    pub const OPEN_FAILED: &str = "Không mở được phiên omp mới.";
    /// A herdr agent pane could not be opened.
    pub const AGENT_PANE_FAILED: &str = "Không mở được agent trong herdr.";
    /// The item could not be saved, so it was not sent.
    pub const SAVE_FAILED: &str = "Chưa lưu được việc nên chưa gửi. Board sẽ thử lại.";
    /// The board restarted while a Claude Code run was in flight.
    pub const CLAUDE_INTERRUPTED: &str =
        "Board khởi động lại khi Claude Code đang chạy. Gửi tiếp để chạy tiếp trong cùng phiên.";
    /// A Claude Code run took too long.
    pub const CLAUDE_TIMEOUT: &str = "Claude Code chạy quá lâu nên đã dừng.";

    /// Sending the item failed.
    #[must_use]
    pub fn send_failed(detail: &str) -> String {
        format!("Gửi việc thất bại: {detail}")
    }

    /// A Claude Code run stopped with an error.
    #[must_use]
    pub fn claude_failed(detail: &str) -> String {
        format!("Claude Code dừng lỗi: {detail}")
    }
}

/// A stored item: the wire shape without the server-computed blocker and conflicts, plus the prompt
/// still owed to the agent and the #n of each item it waits for. Fields are in the order Node writes
/// them.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredWorkItem {
    /// The item's UUID.
    pub id: String,
    /// What the agent is asked to do.
    pub text: String,
    /// Who works on it.
    pub assignee: WorkItemAssignee,
    /// Its status.
    pub status: WorkItemStatus,
    /// Its #n.
    pub sequence: i64,
    /// P0 to P3.
    pub priority: i64,
    /// Ids of the items it waits for.
    pub depends_on: Vec<String>,
    /// The #n of each listed dependency, in `depends_on` order; kept after a dependency is removed.
    pub wait_sequences: Vec<(String, i64)>,
    /// When it was created.
    pub created_at: String,
    /// When it last changed.
    pub updated_at: String,
    /// Its history, at most `WORK_ITEM_HISTORY_MAX` events.
    pub history: Vec<WorkItemEvent>,
    /// The prompt still owed to the agent.
    pub pending_prompt: String,
    /// The "done when" line.
    pub acceptance: Option<String>,
    /// When it was sent.
    pub dispatched_at: Option<String>,
    /// The reason the board shows.
    pub reason: Option<String>,
    /// The agent's result.
    pub result: Option<String>,
    /// The squad run that created it.
    pub squad_run_id: Option<String>,
    /// The repo it works in.
    pub repo: Option<String>,
    /// Its company role.
    pub role: Option<CompanyRole>,
    /// The code areas it locks (always written).
    pub areas: Vec<String>,
    /// The omp subagent it runs under.
    pub agent: Option<String>,
    /// Its isolated worktree.
    pub worktree: Option<WorkItemWorktree>,
    /// The judge's state.
    pub judge: Option<WorkItemJudge>,
    /// Whether the judge's evidence request was already sent (always written). Never leaves the server.
    pub judge_evidence_asked: bool,
    /// Whether its worktree was removed (written only when true).
    pub worktree_removed: bool,
    /// How far its branch travelled.
    pub delivery: Option<WorkItemDelivery>,
    /// Its cloud handoff.
    pub cloud: Option<WorkItemCloud>,
    /// Run the CLI in `repo` itself instead of an isolated worktree (written only when true).
    pub in_place: bool,
    /// The Claude Code run in flight.
    pub claude_run: Option<WorkItemClaudeRun>,
    /// The Antigravity run in flight.
    pub agy_run: Option<WorkItemAgyRun>,
    /// The id of the Claude Code run in flight. Server-only.
    pub claude_run_id: Option<String>,
    /// The last time an archived item was restored to the board.
    pub restored_at: Option<String>,
    /// The process id of the Claude Code run, so a restart can stop a run that outlived the board.
    pub claude_run_pid: Option<i64>,
}

/// Where a folder's work items and role notes sit on disk (`version` is always 1).
#[derive(Debug, Clone, PartialEq)]
pub struct WorkItemsFile {
    /// Bumped on every save.
    pub revision: i64,
    /// The #n the next item gets.
    pub next_sequence: i64,
    /// The items.
    pub items: Vec<StoredWorkItem>,
    /// The role notes.
    pub roles: Vec<AgentRole>,
    /// The squad settings.
    pub settings: SquadSettings,
    /// Sessions the squad opened, oldest first.
    pub squad_session_ids: Vec<String>,
    /// The repo each squad-opened session was opened for, in `squad_session_ids` order.
    pub squad_session_repos: Vec<(String, String)>,
}

/// What a persisted file parsed to.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedWorkItems {
    /// The usable file.
    pub file: WorkItemsFile,
    /// Entries dropped because they failed validation.
    pub dropped: usize,
    /// The file existed but was not a usable file.
    pub corrupt: bool,
}

/// How the service reads one agent this pass. `Unknown` means no decision can be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentObservation {
    /// No decision.
    Unknown,
    /// The agent is gone.
    Gone,
    /// Idle.
    Free,
    /// Working.
    Busy,
    /// Waiting on the user.
    Blocked,
}

/// Why a prompt's text is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRefusal {
    /// Blank text (`empty_text`).
    EmptyText,
    /// Over `WORK_ITEM_TEXT_MAX_BYTES` (`prompt_too_large`).
    PromptTooLarge,
}

/// The wire name of a status.
#[must_use]
pub fn status_name(status: WorkItemStatus) -> &'static str {
    match status {
        WorkItemStatus::Queued => "queued",
        WorkItemStatus::Running => "running",
        WorkItemStatus::NeedsInput => "needs_input",
        WorkItemStatus::Review => "review",
        WorkItemStatus::Done => "done",
        WorkItemStatus::Failed => "failed",
    }
}

fn status_from_name(name: &str) -> Option<WorkItemStatus> {
    [
        WorkItemStatus::Queued,
        WorkItemStatus::Running,
        WorkItemStatus::NeedsInput,
        WorkItemStatus::Review,
        WorkItemStatus::Done,
        WorkItemStatus::Failed,
    ]
    .into_iter()
    .find(|status| status_name(*status) == name)
}

/// The wire name of an assignee kind.
#[must_use]
pub fn assignee_kind_name(kind: WorkItemAssigneeKind) -> &'static str {
    match kind {
        WorkItemAssigneeKind::Herdr => "herdr",
        WorkItemAssigneeKind::Session => "session",
        WorkItemAssigneeKind::NewSession => "new-session",
        WorkItemAssigneeKind::Auto => "auto",
        WorkItemAssigneeKind::Claude => "claude",
        WorkItemAssigneeKind::Agy => "agy",
    }
}

fn assignee_kind_from_name(name: &str) -> Option<WorkItemAssigneeKind> {
    [
        WorkItemAssigneeKind::Herdr,
        WorkItemAssigneeKind::Session,
        WorkItemAssigneeKind::NewSession,
        WorkItemAssigneeKind::Auto,
        WorkItemAssigneeKind::Claude,
        WorkItemAssigneeKind::Agy,
    ]
    .into_iter()
    .find(|kind| assignee_kind_name(*kind) == name)
}

/// The wire name of a history event kind.
#[must_use]
pub fn event_kind_name(kind: WorkItemEventKind) -> &'static str {
    match kind {
        WorkItemEventKind::Created => "created",
        WorkItemEventKind::Assigned => "assigned",
        WorkItemEventKind::Queued => "queued",
        WorkItemEventKind::Dispatched => "dispatched",
        WorkItemEventKind::FollowedUp => "followed_up",
        WorkItemEventKind::Status => "status",
        WorkItemEventKind::Note => "note",
    }
}

fn event_kind_from_name(name: &str) -> Option<WorkItemEventKind> {
    [
        WorkItemEventKind::Created,
        WorkItemEventKind::Assigned,
        WorkItemEventKind::Queued,
        WorkItemEventKind::Dispatched,
        WorkItemEventKind::FollowedUp,
        WorkItemEventKind::Status,
        WorkItemEventKind::Note,
    ]
    .into_iter()
    .find(|kind| event_kind_name(*kind) == name)
}

fn judge_status_name(status: WorkItemJudgeStatus) -> &'static str {
    match status {
        WorkItemJudgeStatus::Running => "running",
        WorkItemJudgeStatus::Waiting => "waiting",
        WorkItemJudgeStatus::Verdict => "verdict",
        WorkItemJudgeStatus::Interrupted => "interrupted",
        WorkItemJudgeStatus::Error => "error",
    }
}

fn judge_verdict_name(verdict: WorkItemJudgeVerdict) -> &'static str {
    match verdict {
        WorkItemJudgeVerdict::Pass => "pass",
        WorkItemJudgeVerdict::Fail => "fail",
        WorkItemJudgeVerdict::NeedEvidence => "need_evidence",
    }
}

/// A canonical UUID, in either case.
#[must_use]
pub fn is_uuid(value: &str) -> bool {
    let groups: Vec<&str> = value.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_uuid_value(value: &Value) -> bool {
    value.as_str().is_some_and(is_uuid)
}

/// `isHerdrPaneId` (`/^[A-Za-z0-9_-]{1,64}:[A-Za-z0-9_-]{1,64}$/`).
fn is_herdr_pane_id(value: &str) -> bool {
    let segment = |part: &str| {
        (1..=64).contains(&part.len())
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    value
        .split_once(':')
        .is_some_and(|(left, right)| segment(left) && segment(right))
}

/// Whether a value is an assignee the server can act on: a member, session, CLI, or automatic choice.
#[must_use]
pub fn is_work_item_assignee(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    let Some(kind) = map
        .get("kind")
        .and_then(Value::as_str)
        .and_then(assignee_kind_from_name)
    else {
        return false;
    };
    match kind {
        WorkItemAssigneeKind::Herdr => map
            .get("paneId")
            .and_then(Value::as_str)
            .is_some_and(is_herdr_pane_id),
        // Whether the session exists is checked against the live roster when the item is sent.
        WorkItemAssigneeKind::Session => map
            .get("sessionId")
            .and_then(Value::as_str)
            .is_some_and(|id| (1..=200).contains(&utf16_len(id))),
        _ => true,
    }
}

/// A valid assignee value, normalized.
fn parse_assignee(value: &Value) -> Option<WorkItemAssignee> {
    if !is_work_item_assignee(value) {
        return None;
    }
    let kind = assignee_kind_from_name(value.get("kind")?.as_str()?)?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(normalize_assignee(&WorkItemAssignee {
        kind,
        pane_id: text("paneId"),
        session_id: text("sessionId"),
    }))
}

/// An assignee with only the fields its kind uses, so stored and compared values stay exact.
#[must_use]
pub fn normalize_assignee(assignee: &WorkItemAssignee) -> WorkItemAssignee {
    let kind = assignee.kind;
    let id = |field: &Option<String>| Some(field.clone().unwrap_or_default());
    match kind {
        WorkItemAssigneeKind::Herdr => WorkItemAssignee {
            kind,
            pane_id: id(&assignee.pane_id),
            session_id: None,
        },
        WorkItemAssigneeKind::Session => WorkItemAssignee {
            kind,
            pane_id: None,
            session_id: id(&assignee.session_id),
        },
        _ => WorkItemAssignee {
            kind,
            pane_id: None,
            session_id: None,
        },
    }
}

/// Stable key for one agent: all items with the same key queue behind one agent.
#[must_use]
pub fn assignee_key(assignee: &WorkItemAssignee) -> String {
    match assignee.kind {
        WorkItemAssigneeKind::Herdr => {
            format!("herdr:{}", assignee.pane_id.as_deref().unwrap_or(""))
        }
        WorkItemAssigneeKind::Session => {
            format!("session:{}", assignee.session_id.as_deref().unwrap_or(""))
        }
        kind => assignee_kind_name(kind).to_owned(),
    }
}

/// Whether an item currently holds its agent: the agent is working on it or waiting on the user.
#[must_use]
pub fn occupies_agent(status: WorkItemStatus) -> bool {
    matches!(status, WorkItemStatus::Running | WorkItemStatus::NeedsInput)
}

/// "Gửi tiếp" / "Yêu cầu bổ sung": an item the agent is not working on can get another prompt.
#[must_use]
pub fn can_follow_up(status: WorkItemStatus) -> bool {
    matches!(
        status,
        WorkItemStatus::Review | WorkItemStatus::Failed | WorkItemStatus::NeedsInput
    )
}

/// Done or failed: the item is over, and counts toward `WORK_ITEM_FINISHED_KEEP`.
#[must_use]
pub fn is_finished(status: WorkItemStatus) -> bool {
    matches!(status, WorkItemStatus::Done | WorkItemStatus::Failed)
}

/// "Giao lại": an item the agent is not working on right now.
#[must_use]
pub fn can_reassign(status: WorkItemStatus) -> bool {
    matches!(
        status,
        WorkItemStatus::Queued | WorkItemStatus::Review | WorkItemStatus::Failed
    )
}

/// "Huỷ"/"Xoá": an item nobody works on can be removed — a queued one never sent, or a finished one.
#[must_use]
pub fn can_cancel(status: WorkItemStatus) -> bool {
    matches!(
        status,
        WorkItemStatus::Queued | WorkItemStatus::Done | WorkItemStatus::Failed
    )
}

/// A user verdict may move any open item or a failed one to done, or any open item to failed.
#[must_use]
pub fn can_mark(status: WorkItemStatus, verdict: WorkItemVerdict) -> bool {
    let same = match verdict {
        WorkItemVerdict::Done => status == WorkItemStatus::Done,
        WorkItemVerdict::Failed => status == WorkItemStatus::Failed,
    };
    status != WorkItemStatus::Done && !same
}

/// Herdr status to what the server does about it. `unknown` counts as busy, like `working`.
#[must_use]
pub fn observe_herdr_status(status: HerdrAgentStatus) -> AgentObservation {
    match status {
        HerdrAgentStatus::Idle | HerdrAgentStatus::Done => AgentObservation::Free,
        HerdrAgentStatus::Blocked => AgentObservation::Blocked,
        HerdrAgentStatus::Working | HerdrAgentStatus::Unknown => AgentObservation::Busy,
    }
}

/// Omp session status to what the server does about it. Parked, paused and stopping sessions are
/// not decided; a stopped, crashed or archived session counts as gone.
#[must_use]
pub fn observe_session_status(status: &str) -> AgentObservation {
    match status {
        "idle" => AgentObservation::Free,
        "waiting_input" => AgentObservation::Blocked,
        "busy" | "starting" => AgentObservation::Busy,
        "stopped" | "crashed" | "archived" => AgentObservation::Gone,
        _ => AgentObservation::Unknown,
    }
}

/// Session status for one assignee. A parked squad session counts as free: a prompt reopens it.
#[must_use]
pub fn observe_assignee_session(status: &str, squad_session: bool) -> AgentObservation {
    if status == "parked" && squad_session {
        AgentObservation::Free
    } else {
        observe_session_status(status)
    }
}

/// Refusal for a prompt's text, or `None` when the text may be sent.
#[must_use]
pub fn refuse_text(text: &str) -> Option<TextRefusal> {
    if js_trim(text).is_empty() {
        return Some(TextRefusal::EmptyText);
    }
    (text.len() > WORK_ITEM_TEXT_MAX_BYTES).then_some(TextRefusal::PromptTooLarge)
}

/// Code-area names as the server keeps them: trimmed, lowercase, forward slashes, no trailing slash.
/// Blanks and repeats are dropped. Callers apply the length and count limits.
#[must_use]
pub fn normalize_areas<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut areas: Vec<String> = Vec::new();
    for value in values {
        let area = js_trim(value)
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_lowercase();
        if !area.is_empty() && !areas.contains(&area) {
            areas.push(area);
        }
    }
    areas
}

/// A history event, with `message` present only when there is one (clipped to the event limit).
#[must_use]
pub fn make_event(at: &str, kind: WorkItemEventKind, message: Option<&str>) -> WorkItemEvent {
    WorkItemEvent {
        at: at.to_owned(),
        kind,
        message: message.map(|message| clip(message, WORK_ITEM_EVENT_MAX_CHARS)),
    }
}

/// The wire shape of a stored item: the same fields without the server-only ones.
#[must_use]
pub fn to_work_item(stored: &StoredWorkItem) -> WorkItem {
    WorkItem {
        id: stored.id.clone(),
        text: stored.text.clone(),
        assignee: stored.assignee.clone(),
        status: stored.status,
        sequence: stored.sequence,
        reason: stored.reason.clone(),
        result: stored.result.clone(),
        priority: stored.priority,
        acceptance: stored.acceptance.clone(),
        depends_on: stored.depends_on.clone(),
        repo: stored.repo.clone(),
        role: stored.role,
        areas: Some(stored.areas.clone()),
        agent: stored.agent.clone(),
        worktree: stored.worktree.clone(),
        claude_run: stored.claude_run.clone(),
        agy_run: stored.agy_run.clone(),
        judge: stored.judge.clone(),
        conflicts: None,
        worktree_removed: stored.worktree_removed.then_some(true),
        delivery: stored.delivery.clone(),
        cloud: stored.cloud.clone(),
        blocker: None,
        squad_run_id: stored.squad_run_id.clone(),
        created_at: stored.created_at.clone(),
        updated_at: stored.updated_at.clone(),
        dispatched_at: stored.dispatched_at.clone(),
        history: stored.history.clone(),
    }
}

/// `nonNegativeInt`.
fn non_negative_int(value: Option<&Value>) -> Option<i64> {
    value.and_then(json_integer).filter(|number| *number >= 0)
}

/// Validates one stored event. Invalid events are dropped, not repaired.
fn parse_event(value: &Value) -> Option<WorkItemEvent> {
    let map = value.as_object()?;
    let at = map.get("at").filter(|at| is_iso_string(at))?.as_str()?;
    let kind = event_kind_from_name(map.get("kind")?.as_str()?)?;
    let message = match map.get("message") {
        None => None,
        Some(Value::String(message)) => Some(message.as_str()),
        Some(_) => return None,
    };
    Some(make_event(at, kind, message))
}

fn run_mode(map: &Map<String, Value>) -> Option<&str> {
    map.get("mode")
        .and_then(Value::as_str)
        .filter(|mode| matches!(*mode, "edit" | "read"))
}

/// Validates a stored Claude Code run. A malformed one is dropped, and its item keeps its status.
fn parse_claude_run(value: &Value) -> Option<WorkItemClaudeRun> {
    let map = value.as_object()?;
    let mode = if run_mode(map)? == "edit" {
        WorkItemClaudeRunMode::Edit
    } else {
        WorkItemClaudeRunMode::Read
    };
    let started_at = map
        .get("startedAt")
        .filter(|at| is_iso_string(at))?
        .as_str()?;
    let session_id = match map.get("sessionId") {
        None => None,
        Some(Value::String(id)) if is_uuid(id) => Some(id.clone()),
        Some(_) => return None,
    };
    Some(WorkItemClaudeRun {
        mode,
        started_at: started_at.to_owned(),
        session_id,
        progress: None,
        interrupted: (map.get("interrupted") == Some(&Value::Bool(true))).then_some(true),
    })
}

/// Validates a stored Antigravity run. Like Node, a stored progress or conversation id is not kept.
fn parse_agy_run(value: &Value) -> Option<WorkItemAgyRun> {
    let map = value.as_object()?;
    let mode = if run_mode(map)? == "edit" {
        WorkItemAgyRunMode::Edit
    } else {
        WorkItemAgyRunMode::Read
    };
    let started_at = map
        .get("startedAt")
        .filter(|at| is_iso_string(at))?
        .as_str()?;
    Some(WorkItemAgyRun {
        mode,
        started_at: started_at.to_owned(),
        pid: non_negative_int(map.get("pid")),
        progress: None,
        interrupted: (map.get("interrupted") == Some(&Value::Bool(true))).then_some(true),
        conversation_id: None,
    })
}

/// Validates a stored judge state. A turn still running when the file was written reads as interrupted.
fn parse_judge(value: &Value) -> Option<WorkItemJudge> {
    let map = value.as_object()?;
    let status_text = map.get("status")?.as_str()?;
    let status = JUDGE_STATUSES
        .into_iter()
        .find(|status| judge_status_name(*status) == status_text)?;
    let verdict_text = map.get("verdict").and_then(Value::as_str);
    let text = |key: &str, max: usize| {
        map.get(key)
            .and_then(Value::as_str)
            .map(|text| clip(text, max))
    };
    Some(WorkItemJudge {
        status: if status == WorkItemJudgeStatus::Running {
            WorkItemJudgeStatus::Interrupted
        } else {
            status
        },
        verdict: JUDGE_VERDICTS
            .into_iter()
            .find(|verdict| Some(judge_verdict_name(*verdict)) == verdict_text),
        reason: text("reason", JUDGE_REASON_MAX_CHARS),
        error: text("error", JUDGE_ERROR_MAX_CHARS),
        follow_ups: non_negative_int(map.get("followUps"))
            .map_or(0, |count| count.min(JUDGE_MAX_FOLLOW_UPS)),
    })
}

/// Validates a stored dependency list: uuids, no duplicates, no self, at most the cap.
fn parse_depends_on(value: Option<&Value>, self_id: &str) -> Option<Vec<String>> {
    let Some(value) = value else {
        return Some(Vec::new());
    };
    let entries = value
        .as_array()
        .filter(|entries| entries.len() <= WORK_ITEM_DEPENDS_MAX)?;
    let mut ids: Vec<String> = Vec::new();
    for entry in entries {
        let id = entry
            .as_str()
            .filter(|id| is_uuid(id) && *id != self_id && !ids.iter().any(|seen| seen == id))?;
        ids.push(id.to_owned());
    }
    Some(ids)
}

/// Keeps the stored #n of each listed dependency; a missing one stays unknown and reads as 0.
fn parse_wait_sequences(value: Option<&Value>, depends_on: &[String]) -> Vec<(String, i64)> {
    let Some(map) = value.and_then(Value::as_object) else {
        return Vec::new();
    };
    depends_on
        .iter()
        .filter_map(|id| non_negative_int(map.get(id)).map(|sequence| (id.clone(), sequence)))
        .collect()
}

/// Validates a stored isolated worktree: a path and a branch name, or nothing.
fn parse_worktree(value: &Value) -> Option<WorkItemWorktree> {
    let map = value.as_object()?;
    let path = map
        .get("path")?
        .as_str()
        .filter(|path| !js_trim(path).is_empty())?;
    let branch = map
        .get("branch")?
        .as_str()
        .filter(|branch| !js_trim(branch).is_empty())?;
    if utf16_len(path) > WORK_ITEM_REPO_MAX_CHARS {
        return None;
    }
    Some(WorkItemWorktree {
        path: js_trim(path).to_owned(),
        branch: js_trim(branch).to_owned(),
    })
}

/// Validates one stored role note.
#[must_use]
pub fn parse_role(value: &Value) -> Option<AgentRole> {
    let map = value.as_object()?;
    let agent = parse_assignee(map.get("agent")?)?;
    if matches!(
        agent.kind,
        WorkItemAssigneeKind::Auto | WorkItemAssigneeKind::Claude | WorkItemAssigneeKind::Agy
    ) {
        return None;
    }
    let description = map.get("description")?.as_str()?;
    if description.chars().count() > ROLE_DESCRIPTION_MAX_CHARS {
        return None;
    }
    let updated_at = map
        .get("updatedAt")
        .filter(|at| is_iso_string(at))?
        .as_str()?;
    Some(AgentRole {
        agent,
        description: description.to_owned(),
        updated_at: updated_at.to_owned(),
    })
}

/// The checks a stored item must pass before any field is read, as Node runs them.
fn passes_item_checks(map: &Map<String, Value>) -> bool {
    let present_and = |key: &str, check: fn(&Value) -> bool| map.get(key).is_none_or(check);
    map.get("id").is_some_and(is_uuid_value)
        && map
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| !js_trim(text).is_empty())
        && map.get("assignee").is_some_and(is_work_item_assignee)
        && map
            .get("status")
            .and_then(Value::as_str)
            .and_then(status_from_name)
            .is_some()
        && non_negative_int(map.get("sequence")).is_some()
        && map.get("createdAt").is_some_and(is_iso_string)
        && map.get("updatedAt").is_some_and(is_iso_string)
        && present_and("restoredAt", is_iso_string)
        && present_and("dispatchedAt", is_iso_string)
        && present_and("result", Value::is_string)
        && present_and("squadRunId", is_uuid_value)
        && present_and("acceptance", Value::is_string)
        && map.get("priority").is_none_or(is_work_item_priority)
}

fn text_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The repo a stored item names: trimmed, non-blank, within the length limit.
fn parse_repo(value: Option<&Value>) -> Option<String> {
    let repo = value?.as_str()?;
    let trimmed = js_trim(repo);
    (!trimmed.is_empty() && utf16_len(repo) <= WORK_ITEM_REPO_MAX_CHARS).then(|| trimmed.to_owned())
}

/// A role a work item may name: the roles a session runs as. The director leads and is not one.
fn parse_item_role(value: Option<&Value>) -> Option<CompanyRole> {
    role_from_name(value?.as_str()?).filter(|role| *role != CompanyRole::Director)
}

fn parse_areas(value: Option<&Value>) -> Vec<String> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    normalize_areas(entries.iter().filter_map(Value::as_str))
        .into_iter()
        .filter(|area| utf16_len(area) <= WORK_ITEM_AREA_MAX_CHARS)
        .take(WORK_ITEM_AREAS_MAX)
        .collect()
}

/// Validates one stored item. Anything that would break the board's invariants is rejected.
#[must_use]
pub fn parse_stored_item(value: &Value) -> Option<StoredWorkItem> {
    let map = value.as_object()?;
    if !passes_item_checks(map) {
        return None;
    }
    let id = map.get("id")?.as_str()?;
    let text = map.get("text")?.as_str()?;
    let depends_on = parse_depends_on(map.get("dependsOn"), id)?;
    let acceptance = map
        .get("acceptance")
        .and_then(Value::as_str)
        .map(|acceptance| clip(js_trim(acceptance), WORK_ITEM_ACCEPTANCE_MAX_CHARS))
        .filter(|acceptance| !acceptance.is_empty());
    let mut history: Vec<WorkItemEvent> = map
        .get("history")
        .and_then(Value::as_array)
        .map_or_default(|events| events.iter().filter_map(parse_event).collect());
    history.drain(..history.len().saturating_sub(WORK_ITEM_HISTORY_MAX));
    let agent = text_field(map, "agent").filter(|agent| is_valid_agent_name(agent));
    let pending_prompt = text_field(map, "pendingPrompt").unwrap_or_else(|| {
        compose_dispatch_prompt(&DispatchPromptParts {
            text,
            acceptance: Some(acceptance.as_deref().unwrap_or("")),
            agent: agent.as_deref(),
            read_only: false,
            engine: None,
        })
    });
    let flag = |key: &str| map.get(key) == Some(&Value::Bool(true));
    Some(StoredWorkItem {
        id: id.to_owned(),
        text: text.to_owned(),
        assignee: parse_assignee(map.get("assignee")?)?,
        status: status_from_name(map.get("status")?.as_str()?)?,
        sequence: non_negative_int(map.get("sequence"))?,
        priority: map
            .get("priority")
            .map_or(Some(WORK_ITEM_PRIORITY_DEFAULT), json_integer)?,
        wait_sequences: parse_wait_sequences(map.get("waitSequences"), &depends_on),
        depends_on,
        created_at: text_field(map, "createdAt")?,
        updated_at: text_field(map, "updatedAt")?,
        history,
        pending_prompt,
        acceptance,
        dispatched_at: text_field(map, "dispatchedAt"),
        reason: text_field(map, "reason"),
        result: text_field(map, "result"),
        squad_run_id: text_field(map, "squadRunId"),
        repo: parse_repo(map.get("repo")),
        role: parse_item_role(map.get("role")),
        areas: parse_areas(map.get("areas")),
        agent,
        worktree: map.get("worktree").and_then(parse_worktree),
        judge: map.get("judge").and_then(parse_judge),
        judge_evidence_asked: flag("judgeEvidenceAsked"),
        worktree_removed: flag("worktreeRemoved"),
        delivery: map.get("delivery").and_then(parse_delivery),
        cloud: map.get("cloud").and_then(parse_work_item_cloud),
        in_place: flag("inPlace"),
        claude_run: map.get("claudeRun").and_then(parse_claude_run),
        agy_run: map.get("agyRun").and_then(parse_agy_run),
        claude_run_id: text_field(map, "claudeRunId"),
        restored_at: text_field(map, "restoredAt"),
        claude_run_pid: map.get("claudeRunPid").and_then(json_integer),
    })
}

/// Keeps the well-formed squad-opened session ids, without repeats, the most recent last.
fn parse_squad_session_ids(value: Option<&Value>) -> Vec<String> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen: HashSet<&str> = HashSet::new();
    let ids: Vec<String> = entries
        .iter()
        .filter_map(Value::as_str)
        .filter(|id| (1..=200).contains(&utf16_len(id)) && seen.insert(id))
        .map(str::to_owned)
        .collect();
    let skip = ids.len().saturating_sub(SQUAD_SESSIONS_KEPT);
    ids.into_iter().skip(skip).collect()
}

/// Keeps the repo each listed squad session was opened for; others, and malformed paths, drop.
fn parse_squad_session_repos(value: Option<&Value>, ids: &[String]) -> Vec<(String, String)> {
    let Some(map) = value.and_then(Value::as_object) else {
        return Vec::new();
    };
    ids.iter()
        .filter_map(|id| parse_repo(map.get(id)).map(|repo| (id.clone(), repo)))
        .collect()
}

/// A file with nothing in it: revision zero, no items, no role notes.
#[must_use]
pub fn empty_work_items_file() -> WorkItemsFile {
    WorkItemsFile {
        revision: 0,
        next_sequence: 0,
        items: Vec::new(),
        roles: Vec::new(),
        settings: squad_settings_default(),
        squad_session_ids: Vec::new(),
        squad_session_repos: Vec::new(),
    }
}

/// A loop from an older build could never be sent: the first item of each loop stops waiting.
fn clear_old_loops(items: &mut [StoredWorkItem]) {
    let index: HashMap<String, usize> = items
        .iter()
        .enumerate()
        .map(|(at, item)| (item.id.clone(), at))
        .collect();
    for at in 0..items.len() {
        let loops = {
            let view: &[StoredWorkItem] = items;
            closes_loop(&view[at].id, &view[at].depends_on, |id| {
                index
                    .get(id)
                    .map(|other| view[*other].depends_on.as_slice())
            })
        };
        if loops {
            items[at].depends_on.clear();
            items[at].wait_sequences.clear();
        }
    }
}

/// Parses a persisted file. A missing file (`None`, or JSON `null`) is empty and not corrupt.
/// Entries that fail validation are dropped and counted. A file that is not an object, or has
/// another version, is corrupt: the caller keeps it aside rather than overwrite it.
#[must_use]
pub fn parse_work_items_file(raw: Option<&Value>) -> ParsedWorkItems {
    let Some(raw) = raw.filter(|raw| !raw.is_null()) else {
        return ParsedWorkItems {
            file: empty_work_items_file(),
            dropped: 0,
            corrupt: false,
        };
    };
    let Some(map) = raw
        .as_object()
        .filter(|map| map.get("version").and_then(json_number) == Some(1.0))
    else {
        return ParsedWorkItems {
            file: empty_work_items_file(),
            dropped: 0,
            corrupt: true,
        };
    };
    let mut dropped = 0;
    let mut seen: HashSet<String> = HashSet::new();
    let mut items: Vec<StoredWorkItem> = Vec::new();
    for entry in map
        .get("items")
        .and_then(Value::as_array)
        .map_or_default(Vec::as_slice)
    {
        match parse_stored_item(entry) {
            Some(item) if seen.insert(item.id.clone()) => items.push(item),
            _ => dropped += 1,
        }
    }
    let mut roles: Vec<AgentRole> = Vec::new();
    for entry in map
        .get("roles")
        .and_then(Value::as_array)
        .map_or_default(Vec::as_slice)
    {
        match parse_role(entry) {
            Some(role) => roles.push(role),
            None => dropped += 1,
        }
    }
    clear_old_loops(&mut items);
    let highest = items.iter().map(|item| item.sequence).max().unwrap_or(-1);
    let squad_session_ids = parse_squad_session_ids(map.get("squadSessionIds"));
    let file = WorkItemsFile {
        revision: non_negative_int(map.get("revision")).unwrap_or(0),
        next_sequence: non_negative_int(map.get("nextSequence"))
            .unwrap_or(0)
            .max(highest + 1),
        items,
        roles,
        settings: parse_squad_settings(map.get("settings")),
        squad_session_repos: parse_squad_session_repos(
            map.get("squadSessionRepos"),
            &squad_session_ids,
        ),
        squad_session_ids,
    };
    ParsedWorkItems {
        file,
        dropped,
        corrupt: false,
    }
}

fn text(value: &str) -> JsonOut {
    JsonOut::String(value.to_owned())
}

/// Builds a JSON object field by field, skipping the fields that are absent.
#[derive(Default)]
struct Fields(Vec<(String, JsonOut)>);

impl Fields {
    fn put(mut self, key: &str, value: JsonOut) -> Self {
        self.0.push((key.to_owned(), value));
        self
    }

    fn opt<T>(self, key: &str, value: Option<T>, to_json: impl FnOnce(T) -> JsonOut) -> Self {
        match value {
            Some(value) => self.put(key, to_json(value)),
            None => self,
        }
    }

    fn done(self) -> JsonOut {
        JsonOut::Object(self.0)
    }
}

fn assignee_json(assignee: &WorkItemAssignee) -> JsonOut {
    Fields::default()
        .put("kind", text(assignee_kind_name(assignee.kind)))
        .opt("paneId", assignee.pane_id.as_deref(), text)
        .opt("sessionId", assignee.session_id.as_deref(), text)
        .done()
}

fn event_json(event: &WorkItemEvent) -> JsonOut {
    Fields::default()
        .put("at", text(&event.at))
        .put("kind", text(event_kind_name(event.kind)))
        .opt("message", event.message.as_deref(), text)
        .done()
}

fn judge_json(judge: &WorkItemJudge) -> JsonOut {
    Fields::default()
        .put("status", text(judge_status_name(judge.status)))
        .put("followUps", JsonOut::Int(judge.follow_ups))
        .opt("verdict", judge.verdict, |verdict| {
            text(judge_verdict_name(verdict))
        })
        .opt("reason", judge.reason.as_deref(), text)
        .opt("error", judge.error.as_deref(), text)
        .done()
}

fn mode_name(edit: bool) -> JsonOut {
    text(if edit { "edit" } else { "read" })
}

fn claude_run_json(run: &WorkItemClaudeRun) -> JsonOut {
    Fields::default()
        .put("mode", mode_name(run.mode == WorkItemClaudeRunMode::Edit))
        .put("startedAt", text(&run.started_at))
        .opt("sessionId", run.session_id.as_deref(), text)
        .opt("progress", run.progress.as_deref(), text)
        .opt("interrupted", run.interrupted, JsonOut::Bool)
        .done()
}

fn agy_run_json(run: &WorkItemAgyRun) -> JsonOut {
    Fields::default()
        .put("mode", mode_name(run.mode == WorkItemAgyRunMode::Edit))
        .put("startedAt", text(&run.started_at))
        .opt("pid", run.pid, JsonOut::Int)
        .opt("conversationId", run.conversation_id.as_deref(), text)
        .opt("progress", run.progress.as_deref(), text)
        .opt("interrupted", run.interrupted, JsonOut::Bool)
        .done()
}

fn worktree_json(worktree: &WorkItemWorktree) -> JsonOut {
    Fields::default()
        .put("path", text(&worktree.path))
        .put("branch", text(&worktree.branch))
        .done()
}

fn delivery_json(delivery: &WorkItemDelivery) -> JsonOut {
    Fields::default()
        .put("checkedAt", text(&delivery.checked_at))
        .put("branch", text(&delivery.branch))
        .put("stage", text(stage_name(delivery.stage)))
        .put("dirtyFiles", JsonOut::Int(delivery.dirty_files))
        .put("commitsAhead", JsonOut::Int(delivery.commits_ahead))
        .put(
            "inStaging",
            delivery.in_staging.map_or(JsonOut::Null, JsonOut::Bool),
        )
        .put("inMain", JsonOut::Bool(delivery.in_main))
        .put("nextStep", text(&delivery.next_step))
        .done()
}

fn cloud_json(cloud: &WorkItemCloud) -> JsonOut {
    Fields::default()
        .put("issue", JsonOut::Int(cloud.issue))
        .put("url", text(&cloud.url))
        .put("branch", text(&cloud.branch))
        .put("repo", text(&cloud.repo))
        .put("state", text(cloud_state_name(cloud.state)))
        .put("startedAt", text(&cloud.started_at))
        .opt("summary", cloud.summary.as_deref(), text)
        .opt("logUrl", cloud.log_url.as_deref(), text)
        .opt("reason", cloud.reason.as_deref(), text)
        .done()
}

fn strings_json(values: &[String]) -> JsonOut {
    JsonOut::Array(values.iter().map(|value| text(value)).collect())
}

fn item_json(item: &StoredWorkItem) -> JsonOut {
    let waits = item
        .wait_sequences
        .iter()
        .map(|(id, sequence)| (id.clone(), JsonOut::Int(*sequence)))
        .collect();
    Fields::default()
        .put("id", text(&item.id))
        .put("text", text(&item.text))
        .put("assignee", assignee_json(&item.assignee))
        .put("status", text(status_name(item.status)))
        .put("sequence", JsonOut::Int(item.sequence))
        .put("priority", JsonOut::Int(item.priority))
        .put("dependsOn", strings_json(&item.depends_on))
        .put("waitSequences", JsonOut::Object(waits))
        .put("createdAt", text(&item.created_at))
        .put("updatedAt", text(&item.updated_at))
        .put(
            "history",
            JsonOut::Array(item.history.iter().map(event_json).collect()),
        )
        .put("pendingPrompt", text(&item.pending_prompt))
        .opt("acceptance", item.acceptance.as_deref(), text)
        .opt("dispatchedAt", item.dispatched_at.as_deref(), text)
        .opt("reason", item.reason.as_deref(), text)
        .opt("result", item.result.as_deref(), text)
        .opt("squadRunId", item.squad_run_id.as_deref(), text)
        .opt("repo", item.repo.as_deref(), text)
        .opt("role", item.role, |role| text(role_name(role)))
        .put("areas", strings_json(&item.areas))
        .opt("agent", item.agent.as_deref(), text)
        .opt("worktree", item.worktree.as_ref(), worktree_json)
        .opt("judge", item.judge.as_ref(), judge_json)
        .put(
            "judgeEvidenceAsked",
            JsonOut::Bool(item.judge_evidence_asked),
        )
        .opt(
            "worktreeRemoved",
            item.worktree_removed.then_some(true),
            JsonOut::Bool,
        )
        .opt("delivery", item.delivery.as_ref(), delivery_json)
        .opt("cloud", item.cloud.as_ref(), cloud_json)
        .opt("inPlace", item.in_place.then_some(true), JsonOut::Bool)
        .opt("claudeRun", item.claude_run.as_ref(), claude_run_json)
        .opt("agyRun", item.agy_run.as_ref(), agy_run_json)
        .opt("claudeRunId", item.claude_run_id.as_deref(), text)
        .opt("restoredAt", item.restored_at.as_deref(), text)
        .opt("claudeRunPid", item.claude_run_pid, JsonOut::Int)
        .done()
}

fn role_json(role: &AgentRole) -> JsonOut {
    Fields::default()
        .put("agent", assignee_json(&role.agent))
        .put("description", text(&role.description))
        .put("updatedAt", text(&role.updated_at))
        .done()
}

fn engine_name(name: &str) -> JsonOut {
    text(name)
}

fn settings_json(settings: &SquadSettings) -> JsonOut {
    let leader = match settings.engine_leader {
        SquadSettingsEngineLeader::Omp => "omp",
        SquadSettingsEngineLeader::Claude => "claude",
        SquadSettingsEngineLeader::Agy => "agy",
    };
    let judge = match settings.engine_judge {
        SquadSettingsEngineJudge::Omp => "omp",
        SquadSettingsEngineJudge::Claude => "claude",
        SquadSettingsEngineJudge::Agy => "agy",
    };
    let worker = match settings.engine_worker {
        SquadSettingsEngineWorker::Omp => "omp",
        SquadSettingsEngineWorker::Claude => "claude",
        SquadSettingsEngineWorker::Agy => "agy",
    };
    let permission = match settings.claude_permission {
        SquadSettingsClaudePermission::Auto => "auto",
        SquadSettingsClaudePermission::AcceptEdits => "acceptEdits",
    };
    Fields::default()
        .put("maxParallel", JsonOut::Int(settings.max_parallel))
        .put(
            "maxSquadSessions",
            JsonOut::Int(settings.max_squad_sessions),
        )
        .opt("maxPerRepo", settings.max_per_repo, JsonOut::Int)
        .put("minFreeRamGb", JsonOut::Number(settings.min_free_ram_gb))
        .opt("minFreeDiskGb", settings.min_free_disk_gb, JsonOut::Number)
        .put("autoJudge", JsonOut::Bool(settings.auto_judge))
        .put("compactSquad", JsonOut::Bool(settings.compact_squad))
        .put("autoApproveNext", JsonOut::Bool(settings.auto_approve_next))
        .put("engineLeader", engine_name(leader))
        .put("engineJudge", engine_name(judge))
        .put("claudeModelLeader", text(&settings.claude_model_leader))
        .put("claudeModelJudge", text(&settings.claude_model_judge))
        .put("engineWorker", engine_name(worker))
        .put("maxClaudeRuns", JsonOut::Int(settings.max_claude_runs))
        .put("maxAgyRuns", JsonOut::Int(settings.max_agy_runs))
        .put("claudeMaxTurns", JsonOut::Int(settings.claude_max_turns))
        .put(
            "claudeMaxBudgetUsd",
            JsonOut::Number(settings.claude_max_budget_usd),
        )
        .put("claudePermission", text(permission))
        .put(
            "claudeAllowedTools",
            strings_json(&settings.claude_allowed_tools),
        )
        .put("claudeWorkerMcp", strings_json(&settings.claude_worker_mcp))
        .done()
}

/// The file as `JSON.stringify(file, null, 2)` writes it: the text a save puts on disk.
#[must_use]
pub fn serialize_work_items_file(file: &WorkItemsFile) -> String {
    let repos = file
        .squad_session_repos
        .iter()
        .map(|(id, repo)| (id.clone(), text(repo)))
        .collect();
    let value = Fields::default()
        .put("version", JsonOut::Int(1))
        .put("revision", JsonOut::Int(file.revision))
        .put("nextSequence", JsonOut::Int(file.next_sequence))
        .put(
            "items",
            JsonOut::Array(file.items.iter().map(item_json).collect()),
        )
        .put(
            "roles",
            JsonOut::Array(file.roles.iter().map(role_json).collect()),
        )
        .put("settings", settings_json(&file.settings))
        .put("squadSessionIds", strings_json(&file.squad_session_ids))
        .put("squadSessionRepos", JsonOut::Object(repos))
        .done();
    stringify(&value, 2)
}
