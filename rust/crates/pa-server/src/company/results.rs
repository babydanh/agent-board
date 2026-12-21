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
    EngineEvent, IdSource as _, WorkerTaskResult, approved_verification_command, record_task_result,
};
use pa_domain::company::policy::resolve_workspace_target;
use pa_protocol::messages::{
    CompanySession, CompanySessionStatus, Task, WorkspaceChange, WorkspaceChangeKind, WriteScope,
    WriteScopeKind,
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
    /// `qa` or `judge`.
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
fn role_session(folder: &Folder, run: &Run, role: &str) -> Result<CompanySession, Failure> {
    let session = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .cloned();
    let Some(session) = session.filter(|s| co::wire(&s.role) == role) else {
        return Err(Failure::new(
            "company_role_forbidden",
            format!("Only a {role} session may do this."),
        ));
    };
    if session.run_epoch != run.run_epoch {
        return Err(Failure::new(
            "stale_run_epoch",
            format!(
                "Session {} is at epoch {}, not {}.",
                session.code, session.run_epoch, run.run_epoch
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
    let session = role_session(folder, run, "worker")?;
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
    if role == "judge" {
        dispatch_judge(folder, task_id, attempt_id).await
    } else {
        dispatch_qa(folder, task_id, attempt_id).await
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
