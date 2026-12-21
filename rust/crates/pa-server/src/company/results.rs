//! The Worker → QA → Judge chain: a Worker's result, the reviewer dispatches it starts and the
//! queue that keeps them while every runner slot is taken (`companyRuntime.ts` 1997-2028,
//! 3011-3131, 3242-3280; `companyCoordinatorRuntime.ts` 753-841, 1043-1147).
//!
//! Locking: the coordinator command holds the folder queue for its checks and its one commit;
//! reviewer dispatches run after the tool call answers (Node's `queueMicrotask`), taking the
//! queue per commit. One drain of the waiting dispatches runs at a time.
//!
//! Scope: stateless; per open folder through [`Folder`] (the queue lives in its `Runs`).

use std::path::Path;
use std::sync::Arc;

use pa_domain::company::engine::{
    EngineEvent, IdSource as _, ReviewVerdictKind, ReviewerVerdict, WorkerTaskResult,
    approved_verification_command, record_judge_verdict, record_qa_verdict, record_task_result,
};
use pa_domain::company::policy::resolve_workspace_target;
use pa_domain::company::session_log::SessionLogInput;
use pa_protocol::messages::{
    CompanySession, CompanySessionLogEntryKind, CompanySessionStatus, Task, TaskStatus,
    WorkspaceChange, WorkspaceChangeKind, WriteScope, WriteScopeKind,
};
use serde_json::{Map, Value, json};

use crate::company::chat::acquire_role;
use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::{CsprngIds, Folder};
use crate::company::os_fs::OsFs;
use crate::company::rpc::{known_keys, read_records, read_string};
use crate::company::runs::Run;

/// A reviewer dispatch waiting for a runner slot (`pendingReviewerDispatches`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReviewer {
    /// `qa`, `judge` or `report` (the Judge asked for the Contract's report).
    pub role: &'static str,
    /// Task under review.
    pub task_id: String,
    /// Attempt under review.
    pub attempt_id: String,
}

/// `normalizeChange` (`companyRuntime.ts:3685-3701`).
fn change_of(
    row: &Map<String, Value>,
) -> Result<(String, WorkspaceChangeKind, String, Option<String>), Failure> {
    let path = read_string(row, "path");
    let kind = match read_string(row, "kind") {
        Some("create") => Some(WorkspaceChangeKind::Create),
        Some("modify") => Some(WorkspaceChangeKind::Modify),
        Some("delete") => Some(WorkspaceChangeKind::Delete),
        _ => None,
    };
    let (Some(path), Some(kind)) = (path, kind) else {
        return Err(Failure::new(
            "company_payload_invalid",
            "Each change needs a path and a kind of create, modify or delete.",
        ));
    };
    let summary = read_string(row, "summary").unwrap_or_default().to_owned();
    let diff = read_string(row, "diffArtifactId").map(str::to_owned);
    Ok((path.to_owned(), kind, summary, diff))
}

/// `submitTaskResult` (`companyRuntime.ts:3011-3046`): the result is evidence for QA, which is
/// dispatched after this call answers.
///
/// # Errors
/// `company_payload_unknown_field`, `company_payload_invalid`; [`record_result`]'s refusals.
pub async fn submit_task_result(
    folder: &Arc<Folder>,
    run: &Run,
    payload: &Map<String, Value>,
) -> Result<Value, Failure> {
    known_keys(payload, &["taskId", "attemptId", "summary", "changes"])?;
    let (Some(task_id), Some(attempt_id)) = (
        read_string(payload, "taskId"),
        read_string(payload, "attemptId"),
    ) else {
        return Err(Failure::new(
            "company_payload_invalid",
            "taskId and attemptId are required for a task result.",
        ));
    };
    let changes = read_records(payload, "changes")
        .unwrap_or_default()
        .into_iter()
        .map(change_of)
        .collect::<Result<Vec<_>, Failure>>()?;
    let revision = record_result(folder, run, task_id, attempt_id, changes).await?;
    // The bridge holds this answer until the chain a dispatch starts returns, so QA is sent
    // after it (Node's `queueMicrotask`).
    let (folder, task_id, attempt_id) = (
        Arc::clone(folder),
        task_id.to_owned(),
        attempt_id.to_owned(),
    );
    tokio::spawn(async move {
        if let Err(error) = dispatch_or_queue(&folder, "qa", &task_id, &attempt_id).await {
            eprintln!("[Pixel Agents] QA dispatch failed: {}", error.code);
        }
    });
    Ok(json!({ "accepted": true, "revision": revision, "taskStatus": "verifying" }))
}

/// `assertRoleSession` (`companyCoordinatorRuntime.ts:1043-1059`).
pub(crate) fn role_session(
    folder: &Folder,
    session_id: &str,
    run_epoch: i64,
    role: &str,
) -> Result<CompanySession, Failure> {
    let session = folder.store().state().sessions.get(session_id).cloned();
    let Some(session) = session.filter(|s| co::wire(&s.role) == role) else {
        return Err(Failure::new(
            "company_role_forbidden",
            format!("Only a {role} session may do this."),
        ));
    };
    if session.run_epoch != run_epoch {
        return Err(Failure::new(
            "stale_run_epoch",
            format!(
                "Session {} is at epoch {}, not {}.",
                session.code, session.run_epoch, run_epoch
            ),
        ));
    }
    Ok(session)
}

/// `submitTaskResult` of the coordinator (`companyCoordinatorRuntime.ts:753-841`): the changes
/// are checked, the result recorded and the Worker's assignment released in the same event.
///
/// # Errors
/// `company_role_forbidden`, `stale_run_epoch`, `task_not_found`,
/// `task_not_active_for_session`, `contract_not_found`, `contract_not_running`,
/// `attempt_not_found`, [`checked_change`]'s refusals, `duplicate_change_path`;
/// `record_task_result`'s.
async fn record_result(
    folder: &Folder,
    run: &Run,
    task_id: &str,
    attempt_id: &str,
    declared: Vec<(String, WorkspaceChangeKind, String, Option<String>)>,
) -> Result<i64, Failure> {
    let _turn = folder.coordinator.turn().await;
    let session = role_session(folder, &run.session_id, run.run_epoch, "worker")?;
    let state = folder.store().state().clone();
    let Some(task) = state.tasks.get(task_id) else {
        return Err(Failure::new(
            "task_not_found",
            format!("Unknown task: {task_id}"),
        ));
    };
    if session.active_task_id.as_deref() != Some(task.id.as_str()) {
        return Err(Failure::new(
            "task_not_active_for_session",
            format!(
                "Worker session {} is not working on task {}.",
                session.code, task.code
            ),
        ));
    }
    let Some(contract) = state.contracts.get(&task.contract_id) else {
        return Err(Failure::new(
            "contract_not_found",
            format!("Unknown Contract: {}", task.contract_id),
        ));
    };
    let status = co::wire(&contract.status);
    if status != "approved" && status != "running" {
        return Err(Failure::new(
            "contract_not_running",
            format!(
                "Contract {} is {status}; work needs an approved Contract.",
                contract.code
            ),
        ));
    }
    if !state.attempts.contains_key(attempt_id) {
        return Err(Failure::new(
            "attempt_not_found",
            format!("Unknown attempt: {attempt_id}"),
        ));
    }
    let mut changes: Vec<WorkspaceChange> = Vec::new();
    for change in declared {
        let checked = checked_change(folder, change, task)?;
        if changes.iter().any(|c| c.path == checked.path) {
            return Err(Failure::new(
                "duplicate_change_path",
                format!("Path {} is reported twice in one result.", checked.path),
            ));
        }
        changes.push(checked);
    }
    let result = record_task_result(
        &state,
        &WorkerTaskResult {
            task_id: task.id.clone(),
            attempt_id: attempt_id.to_owned(),
            session_id: run.session_id.clone(),
            run_epoch: run.run_epoch,
            changes,
            now: co::now(),
            new_event: EngineEvent {
                id: CsprngIds.next_id(),
            },
        },
    )?;
    let Some(mut event) = result.events.into_iter().next() else {
        return Err(Failure::new(
            "task_result_failed",
            "Chuyển trạng thái kết quả nhiệm vụ không tạo ra sự kiện nào.",
        ));
    };
    // The assignment is released in the event that accepts the result: a role still holding its
    // task is never parked, and nothing earlier may release it (it authorizes this very call).
    let mut released = session;
    released.active_task_id = None;
    event
        .changes
        .push(co::put("session", &run.session_id, co::to_json(&released))?);
    co::commit_event(folder, &event)?;
    Ok(event.sequence)
}

/// `scopeCovers` (`companyCoordinatorRuntime.ts:2035-2047`).
fn covers(scope: &WriteScope, target: &str) -> bool {
    let fold = |p: &str| {
        let slashed = p.replace('\\', "/");
        slashed
            .strip_prefix("./")
            .unwrap_or(&slashed)
            .to_lowercase()
    };
    let (scoped, normalized) = (fold(&scope.path), fold(target));
    if scoped.is_empty() || scoped == "." {
        return true;
    }
    if scope.kind == WriteScopeKind::File {
        return normalized == scoped;
    }
    normalized == scoped || normalized.starts_with(&format!("{scoped}/"))
}

/// `path.isAbsolute` on Windows, or a drive prefix.
fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with(['/', '\\'])
        || Path::new(path).is_absolute()
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

/// `validateChange` (`companyCoordinatorRuntime.ts:1094-1147`): relative, inside the workspace,
/// inside a write scope that allows the operation (none allows a delete), summarized, and citing
/// a stored diff.
fn checked_change(
    folder: &Folder,
    (path, kind, summary, diff): (String, WorkspaceChangeKind, String, Option<String>),
    task: &Task,
) -> Result<WorkspaceChange, Failure> {
    let blank = |s: &str| pa_domain::company::work_items::js::js_trim(s).is_empty();
    if blank(&path) {
        return Err(Failure::new(
            "invalid_change_path",
            "Một thay đổi được báo cáo cần có đường dẫn không rỗng.",
        ));
    }
    if is_absolute(&path) {
        return Err(Failure::new(
            "change_path_not_relative",
            format!("A reported change path must be workspace-relative: {path}"),
        ));
    }
    if resolve_workspace_target(&OsFs, Path::new(&folder.path), &path).is_none() {
        return Err(Failure::new(
            "change_path_outside_workspace",
            format!("A reported change resolves outside the workspace: {path}"),
        ));
    }
    let Some(scope) = task.write_scopes.iter().find(|s| covers(s, &path)) else {
        return Err(Failure::new(
            "change_outside_write_scope",
            format!("Task {} has no write scope covering {path}.", task.code),
        ));
    };
    if !scope
        .operations
        .iter()
        .any(|op| co::wire(op) == co::wire(&kind))
    {
        return Err(Failure::new(
            "change_operation_not_allowed",
            format!(
                "Write scope {} does not allow a {}.",
                scope.path,
                co::wire(&kind)
            ),
        ));
    }
    if blank(&summary) {
        return Err(Failure::new(
            "invalid_change_summary",
            format!("A reported change needs a summary: {path}"),
        ));
    }
    let diff = diff.filter(|d| !d.is_empty());
    if let Some(id) = diff
        .as_deref()
        .filter(|id| !folder.store().has_artifact(id))
    {
        return Err(Failure::new(
            "change_artifact_not_found",
            format!("Diff artifact {id} was never stored."),
        ));
    }
    Ok(WorkspaceChange {
        path,
        kind,
        summary,
        diff_artifact_id: diff,
    })
}

/// `dispatchReviewerOrQueue` (`companyRuntime.ts:3114-3131`): sent now, or after parking one
/// idle session, or kept for the next idle run. True when nothing is left to retry.
///
/// # Errors
/// A failed commit or dispatch.
pub async fn dispatch_or_queue(
    folder: &Arc<Folder>,
    role: &'static str,
    task_id: &str,
    attempt_id: &str,
) -> Result<bool, Failure> {
    // One report request per Contract waits or runs at a time: the last two tasks passing at
    // once would otherwise ask a Judge twice.
    let report_of = if role == "report" {
        contract_of(folder, task_id)
    } else {
        None
    };
    if let Some(contract_id) = &report_of
        && !folder
            .runs
            .claim_report(contract_id, |session| judge_busy(folder, session))
    {
        return Ok(true);
    }
    let result = send_or_queue(folder, role, task_id, attempt_id).await;
    if result.is_err()
        && let Some(contract_id) = &report_of
    {
        folder.runs.release_report(contract_id);
    }
    result
}

fn contract_of(folder: &Folder, task_id: &str) -> Option<String> {
    let store = folder.store();
    store
        .state()
        .tasks
        .get(task_id)
        .map(|task| task.contract_id.clone())
}

/// The session is still in a turn (the report request it took is running).
fn judge_busy(folder: &Folder, session_id: &str) -> bool {
    let store = folder.store();
    store
        .state()
        .sessions
        .get(session_id)
        .is_some_and(|s| co::wire(&s.status) == "busy")
}

async fn send_or_queue(
    folder: &Arc<Folder>,
    role: &'static str,
    task_id: &str,
    attempt_id: &str,
) -> Result<bool, Failure> {
    if send(folder, role, task_id, attempt_id).await? {
        return Ok(true);
    }
    if folder.runs.park_one_idle(folder).await && send(folder, role, task_id, attempt_id).await? {
        return Ok(true);
    }
    folder.runs.queue_reviewer(PendingReviewer {
        role,
        task_id: task_id.to_owned(),
        attempt_id: attempt_id.to_owned(),
    });
    Ok(false)
}

async fn send(
    folder: &Folder,
    role: &str,
    task_id: &str,
    attempt_id: &str,
) -> Result<bool, Failure> {
    match role {
        "judge" => dispatch_judge(folder, task_id, attempt_id).await,
        "report" => maybe_publish_report(folder, task_id).await,
        _ => dispatch_qa(folder, task_id, attempt_id).await,
    }
}

/// `drainPendingReviewerDispatches` (`companyRuntime.ts:2011-2028`): the oldest first; when no
/// slot frees, one idle session is parked, and the drain stops when none can be.
pub async fn drain_pending(folder: &Arc<Folder>) {
    while let Some(pending) = folder.runs.next_reviewer() {
        match send(folder, pending.role, &pending.task_id, &pending.attempt_id).await {
            Ok(true) => folder.runs.reviewer_sent(&pending),
            Ok(false) if folder.runs.park_one_idle(folder).await => {}
            Ok(false) => return,
            Err(error) => {
                eprintln!(
                    "[Pixel Agents] a waiting reviewer dispatch failed: {}",
                    error.code
                );
                return;
            }
        }
    }
}

/// The task, its Contract and a reviewer session bound to the task (`activeTaskId`, busy), or
/// `None` when there is nothing to review (`Some(None)`: no slot yet).
async fn bind_reviewer(
    folder: &Folder,
    role: &str,
    task_id: &str,
) -> Result<Option<Option<(Value, Value, CompanySession)>>, Failure> {
    let (task, contract) = {
        let store = folder.store();
        let state = store.state();
        let Some(task) = state.tasks.get(task_id) else {
            return Ok(None);
        };
        let Some(contract) = state.contracts.get(&task.contract_id) else {
            return Ok(None);
        };
        (co::to_json(task), co::to_json(contract))
    };
    let workstream = contract["tasks"][0]["workstreamId"]
        .as_str()
        .or_else(|| contract["id"].as_str())
        .unwrap_or_default()
        .to_owned();
    let Some(session) = acquire_role(folder, role, &workstream).await? else {
        return Ok(Some(None));
    };
    // The reviewer may only report on the task its session is working on, so the binding is
    // committed before the prompt is delivered.
    let mut bound = session.clone();
    bound.active_task_id = Some(task_id.to_owned());
    bound.status = CompanySessionStatus::Busy;
    bound.last_used_at = co::now();
    {
        let _turn = folder.coordinator.turn().await;
        co::commit(
            folder,
            vec![co::put("session", &session.id, co::to_json(&bound))?],
        )?;
    }
    let mut briefed = session;
    briefed.status = CompanySessionStatus::Busy;
    Ok(Some(Some((task, contract, briefed))))
}

fn joined(values: &Value) -> String {
    values
        .as_array()
        .map_or_default(|v| v.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .join(", ")
}

async fn deliver(folder: &Folder, session: &CompanySession, body: &str) -> Result<(), Failure> {
    let text = crate::company::briefs::compose(folder, session, body)?;
    let dist_dir = folder.runs.dist_dir().unwrap_or_default();
    folder
        .runs
        .dispatch(folder, &session.id, &text, "prompt", &[], &dist_dir)
        .await
}

fn header(contract: &Value) -> String {
    format!(
        "Contract {}, id {}, revision {}. ",
        contract["code"].as_str().unwrap_or_default(),
        contract["id"].as_str().unwrap_or_default(),
        contract["revision"],
    )
}

/// `dispatchQaForTask` (`companyRuntime.ts:3048-3108`): QA is told the command ids bound to the
/// task's criteria, or to judge the files itself when no command proves them.
async fn dispatch_qa(folder: &Folder, task_id: &str, attempt_id: &str) -> Result<bool, Failure> {
    let command_ids: Vec<String> = {
        let store = folder.store();
        let state = store.state();
        let Some(task) = state.tasks.get(task_id) else {
            return Ok(true);
        };
        // Profiles in key order (Node: insertion order of the settings object).
        state
            .settings
            .verification_profiles
            .values()
            .filter(|p| {
                p.criterion_ids
                    .iter()
                    .any(|id| task.acceptance.contains(id))
            })
            .flat_map(|p| p.commands.iter().map(|c| c.id.clone()))
            .filter(|id| approved_verification_command(state, task, id).is_some())
            .collect()
    };
    let Some(bound) = bind_reviewer(folder, "qa", task_id).await? else {
        return Ok(true);
    };
    let Some((task, contract, session)) = bound else {
        return Ok(false);
    };
    let how = if command_ids.is_empty() {
        "No command proves these criteria: read the files the task changed and judge them against the criteria yourself. ".to_owned()
    } else {
        format!(
            "Run {} with company_verify. Evidence: (fill in from the company_verify result). ",
            command_ids.join(", ")
        )
    };
    let body = format!(
        "{}Verify task {} (task id {}, attempt id {attempt_id}). {how}Criteria: {}. Submit the verdict with company_qa_result.",
        header(&contract),
        task["code"].as_str().unwrap_or_default(),
        task["id"].as_str().unwrap_or_default(),
        joined(&task["acceptance"]),
    );
    deliver(folder, &session, &body).await?;
    Ok(true)
}

/// `dispatchJudgeForTask` (`companyRuntime.ts:3242-3280`): the Judge weighs the attempt's
/// evidence against the task's criteria.
async fn dispatch_judge(folder: &Folder, task_id: &str, attempt_id: &str) -> Result<bool, Failure> {
    let mut evidence: Vec<String> = folder
        .store()
        .state()
        .attempts
        .get(attempt_id)
        .map_or_default(|a| a.evidence_ids.clone());
    let mut seen = std::collections::HashSet::new();
    evidence.retain(|id| seen.insert(id.clone()));
    let Some(bound) = bind_reviewer(folder, "judge", task_id).await? else {
        return Ok(true);
    };
    let Some((task, contract, session)) = bound else {
        return Ok(false);
    };
    let body = format!(
        "{}Judge task {} (task id {}, attempt id {attempt_id}). Evidence: {}. Criteria: {}. Submit both with the verdict to company_judge_result.",
        header(&contract),
        task["code"].as_str().unwrap_or_default(),
        task["id"].as_str().unwrap_or_default(),
        evidence.join(", "),
        joined(&task["acceptance"]),
    );
    deliver(folder, &session, &body).await?;
    Ok(true)
}

/// Task id, attempt id, verdict, and the criterion ids, evidence ids and notes.
type ReviewerInput = (String, String, ReviewVerdictKind, [Vec<String>; 3]);

/// `readReviewerInput` (`companyRuntime.ts:3188-3219`).
fn reviewer_input(payload: &Map<String, Value>) -> Result<ReviewerInput, Failure> {
    known_keys(
        payload,
        &[
            "taskId",
            "attemptId",
            "verdict",
            "criterionIds",
            "evidenceIds",
            "notes",
        ],
    )?;
    let (Some(task_id), Some(attempt_id), Some(verdict)) = (
        read_string(payload, "taskId"),
        read_string(payload, "attemptId"),
        read_string(payload, "verdict"),
    ) else {
        return Err(Failure::new(
            "company_payload_invalid",
            "taskId, attemptId and verdict are required for a reviewer result.",
        ));
    };
    let verdict = match verdict {
        "pass" => ReviewVerdictKind::Pass,
        "fail" => ReviewVerdictKind::Fail,
        other => {
            return Err(Failure::new(
                "company_payload_invalid",
                format!("Unknown verdict: {other}."),
            ));
        }
    };
    let strings = |key| read_strings(payload, key).unwrap_or_default();
    Ok((
        task_id.to_owned(),
        attempt_id.to_owned(),
        verdict,
        [
            strings("criterionIds"),
            strings("evidenceIds"),
            strings("notes"),
        ],
    ))
}

/// `readStringArray`: every element a string, or nothing.
fn read_strings(source: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    source
        .get(key)?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// `submitQaResult` / `submitJudgeResult` (`companyRuntime.ts:3166-3186`): the verdict is
/// recorded and logged; a closing pass lets the DAG go on, a QA pass goes to the Judge, a fail
/// goes back to the Worker.
///
/// # Errors
/// `company_payload_unknown_field`, `company_payload_invalid`; [`record_verdict`]'s refusals.
pub async fn submit_reviewer_result(
    folder: &Arc<Folder>,
    run: &Run,
    role: &'static str,
    payload: &Map<String, Value>,
) -> Result<Value, Failure> {
    let (task_id, attempt_id, verdict, [criterion_ids, evidence_ids, notes]) =
        reviewer_input(payload)?;
    let input = ReviewerVerdict {
        task_id,
        attempt_id,
        session_id: run.session_id.clone(),
        run_epoch: run.run_epoch,
        verdict,
        evidence_ids,
        criterion_ids,
        notes,
        now: co::now(),
        new_event: EngineEvent {
            id: CsprngIds.next_id(),
        },
    };
    let (revision, task_status) = record_verdict(folder, role, &input).await?;
    log_verdict(folder, run, role, &input);
    after_review(folder, run, &input, &task_status).await?;
    Ok(json!({ "accepted": true, "revision": revision, "taskStatus": task_status }))
}

/// `reviewerResult` (`companyCoordinatorRuntime.ts:971-1041`): the reviewer's assignment is
/// released in the event that records its verdict.
///
/// # Errors
/// `company_role_forbidden`, `stale_run_epoch`, `task_not_found`,
/// `task_not_active_for_session`, `attempt_not_found`; `record_qa_verdict`'s or
/// `record_judge_verdict`'s.
async fn record_verdict(
    folder: &Folder,
    role: &str,
    input: &ReviewerVerdict,
) -> Result<(i64, String), Failure> {
    let _turn = folder.coordinator.turn().await;
    let session = role_session(folder, &input.session_id, input.run_epoch, role)?;
    let state = folder.store().state().clone();
    let Some(task) = state.tasks.get(&input.task_id) else {
        return Err(Failure::new(
            "task_not_found",
            format!("Unknown task: {}", input.task_id),
        ));
    };
    if session.active_task_id.as_deref() != Some(task.id.as_str()) {
        let who = if role == "qa" { "QA" } else { "Judge" };
        return Err(Failure::new(
            "task_not_active_for_session",
            format!(
                "{who} session {} is not reviewing task {}.",
                session.code, task.code
            ),
        ));
    }
    if !state.attempts.contains_key(&input.attempt_id) {
        return Err(Failure::new(
            "attempt_not_found",
            format!("Unknown attempt: {}", input.attempt_id),
        ));
    }
    let result = if role == "qa" {
        record_qa_verdict(&state, input)?
    } else {
        record_judge_verdict(&state, input)?
    };
    let Some(mut event) = result.events.into_iter().next() else {
        return Err(Failure::new(
            "review_failed",
            "Chuyển trạng thái người đánh giá không tạo ra sự kiện nào.",
        ));
    };
    let mut released = session;
    released.active_task_id = None;
    event.changes.push(co::put(
        "session",
        &input.session_id,
        co::to_json(&released),
    )?);
    co::commit_event(folder, &event)?;
    let status = folder
        .store()
        .state()
        .tasks
        .get(&input.task_id)
        .map_or_else(|| co::wire(&task.status), |t| co::wire(&t.status));
    Ok((event.sequence, status))
}

/// `logVerdict` (`companyRuntime.ts:707-719`).
fn log_verdict(folder: &Folder, run: &Run, role: &str, input: &ReviewerVerdict) {
    let passed = input.verdict == ReviewVerdictKind::Pass;
    let label = crate::company::chat::role_label(role);
    let headline = if passed {
        format!("{label} chấp thuận.")
    } else {
        format!("{label} yêu cầu sửa.")
    };
    let text = std::iter::once(headline)
        .chain(input.notes.iter().cloned())
        .collect::<Vec<_>>()
        .join("\n");
    let mut entry = SessionLogInput::new(CompanySessionLogEntryKind::Verdict, run.run_epoch, &text);
    entry.ok = Some(passed);
    entry.task_id = Some(input.task_id.clone());
    folder.runs.log(folder).record(&run.session_id, entry);
}

/// `afterReview` (`companyRuntime.ts:3226-3263`).
async fn after_review(
    folder: &Arc<Folder>,
    run: &Run,
    input: &ReviewerVerdict,
    task_status: &str,
) -> Result<(), Failure> {
    let passed = input.verdict == ReviewVerdictKind::Pass;
    if passed && task_status == "done" {
        folder.runs.release_task(&input.task_id);
        // Publishing can start another Judge turn, so it runs after this call answers. It waits
        // for a Judge like any reviewer dispatch (deviation: Node's dispatchReviewer drops it
        // when the only Judge is still in this turn and no runner slot is free).
        let (shared, task_id, attempt_id) = (
            Arc::clone(folder),
            input.task_id.clone(),
            input.attempt_id.clone(),
        );
        tokio::spawn(async move {
            if let Err(error) = dispatch_or_queue(&shared, "report", &task_id, &attempt_id).await {
                eprintln!("[Pixel Agents] report publish failed: {}", error.code);
            }
        });
        folder.runs.request_dispatch(None);
        return Ok(());
    }
    if passed && run.role == "qa" {
        // A QA pass is evidence, not an outcome: only the Judge closes a task.
        let (folder, task_id, attempt_id) = (
            Arc::clone(folder),
            input.task_id.clone(),
            input.attempt_id.clone(),
        );
        tokio::spawn(async move {
            if let Err(error) = dispatch_or_queue(&folder, "judge", &task_id, &attempt_id).await {
                eprintln!("[Pixel Agents] Judge dispatch failed: {}", error.code);
            }
        });
        return Ok(());
    }
    if passed {
        return Ok(());
    }
    request_repair(folder, run, &input.task_id).await
}

/// `MAX_REPAIR_ATTEMPTS`.
const MAX_REPAIR_ATTEMPTS: usize = 3;

/// One task row put, under the queue.
async fn put_task(folder: &Folder, task: &Task) -> Result<(), Failure> {
    let _turn = folder.coordinator.turn().await;
    co::commit(folder, vec![co::put("task", &task.id, co::to_json(task))?])
}

/// `requestRepair` (`companyRuntime.ts:3297-3388`): one bounded repair by the same live
/// Worker on a new attempt; without that Worker the task goes back to the queue; past the last
/// attempt it fails.
async fn request_repair(folder: &Folder, run: &Run, task_id: &str) -> Result<(), Failure> {
    let Some(mut task) = folder.store().state().tasks.get(task_id).cloned() else {
        return Ok(());
    };
    if task.attempt_ids.len() >= MAX_REPAIR_ATTEMPTS {
        task.status = TaskStatus::Failed;
        task.route_reason = format!("đã hết {MAX_REPAIR_ATTEMPTS} lần thử sửa chữa");
        put_task(folder, &task).await?;
        folder.runs.release_task(task_id);
        return Ok(());
    }
    let worker = task.session_id.as_deref().and_then(|id| folder.runs.of(id));
    let Some(worker) = worker else {
        task.status = TaskStatus::Ready;
        "đã yêu cầu sửa chữa; nhân viên gốc không còn tồn tại".clone_into(&mut task.route_reason);
        put_task(folder, &task).await?;
        folder.runs.release_task(task_id);
        folder.runs.request_dispatch(None);
        return Ok(());
    };
    let attempt_id = CsprngIds.next_id();
    let attempt = json!({
        "id": attempt_id, "taskId": task.id, "sessionId": worker.session_id,
        "runEpoch": worker.run_epoch, "startedAt": co::now(), "status": "running",
        "changes": [], "evidenceIds": [],
    });
    task.status = TaskStatus::ChangesRequested;
    task.attempt_ids.push(attempt_id.clone());
    task.route_reason = format!(
        "được {} yêu cầu sửa chữa",
        crate::company::chat::role_label(&run.role)
    );
    {
        let _turn = folder.coordinator.turn().await;
        co::commit(
            folder,
            vec![
                co::put("task", &task.id, co::to_json(&task))?,
                co::put("attempt", &attempt_id, attempt)?,
            ],
        )?;
    }
    // The repair names the task and attempt ids: `company_task_result` takes both.
    let text = format!(
        "The reviewers asked for changes on {} (task id {}, attempt id {attempt_id}). Repair the work inside the same write scopes and report again with company_task_result.",
        task.code, task.id
    );
    let dist_dir = folder.runs.dist_dir().unwrap_or_default();
    folder
        .runs
        .dispatch(
            folder,
            &worker.session_id,
            &text,
            "follow_up",
            &[],
            &dist_dir,
        )
        .await
}

/// `maybePublishReport` (`companyRuntime.ts:3390-3398`): once every task of `task_id`'s Contract
/// is done, a Judge publishes the final report. True when nothing is left to send (no Contract, a
/// task still open, or a Judge took the instruction); false when no Judge was free.
async fn maybe_publish_report(folder: &Folder, task_id: &str) -> Result<bool, Failure> {
    let Some(contract_id) = contract_of(folder, task_id) else {
        return Ok(true);
    };
    match ask_for_report(folder, task_id).await {
        // No Judge free yet: the claim waits with the request.
        Ok(Some(None)) => Ok(false),
        Ok(Some(Some(session_id))) => {
            folder
                .runs
                .report_asked(&contract_id, session_id, |s| judge_busy(folder, s));
            Ok(true)
        }
        // Not due or already published: the claim ends.
        Ok(None) => {
            folder.runs.release_report(&contract_id);
            Ok(true)
        }
        // A queued request stays queued and keeps the claim; `dispatch_or_queue` ends the
        // claim of a direct request that failed.
        Err(error) => Err(error),
    }
}

/// The Judge session asked for the report (`Some(None)`: none free yet); `None` when nothing
/// is to ask.
async fn ask_for_report(folder: &Folder, task_id: &str) -> Result<Option<Option<String>>, Failure> {
    let (contract, open) = {
        let store = folder.store();
        let state = store.state();
        let contract = state
            .tasks
            .get(task_id)
            .and_then(|task| state.contracts.get(&task.contract_id));
        let Some(contract) = contract else {
            return Ok(None);
        };
        // Already published (another task's pass asked first): nothing more to ask.
        if state.reports.contains_key(&contract.id) {
            return Ok(None);
        }
        // Deviation from Node 3391 (contract.tasks, frozen at approval): the live task rows decide.
        let open = crate::company::report::live_tasks(state, contract)
            .iter()
            .any(|t| t.status != TaskStatus::Done);
        (co::to_json(contract), open)
    };
    if open {
        return Ok(None);
    }
    let instruction = format!(
        "Every task in {} is done. Publish the final report with company_report.",
        contract["code"].as_str().unwrap_or_default()
    );
    crate::company::review::dispatch_reviewer(folder, "judge", &contract, &instruction)
        .await
        .map(Some)
}
