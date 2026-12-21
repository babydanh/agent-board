//! `company_verify`: QA runs one approved verification command for real and the evidence is
//! recorded (`companyRuntime.ts` 3133-3164 `runVerificationCommand`, 663-704 `logCommand`;
//! `companyCoordinatorRuntime.ts` 837-956 `verifyTask`, 1061-1083 `assertLiveAttempt`, 1987-1998
//! the aborts).
//!
//! Only a command of a verification profile approved for the task QA reviews can run (fail
//! closed: any other id is `verification_command_not_approved` and nothing starts). The process
//! runs OUTSIDE the folder's write queue (a minute-long suite must not hold every other company
//! command), then the session, attempt and task are checked again, so a run whose session moved on
//! commits nothing. The process itself is [`crate::company::verify_proc::OsProcess`] (argv-only,
//! Job Object, bounded output, timeout) under `pa_domain`'s ported runner.
//!
//! Locking: the queue is held for the checks before the run and for the one commit after it,
//! never across the process. The store lock is taken only to read and to write each artifact.
//!
//! Scope: one [`Verifications`] per open folder (owned by its [`Folder`]); one running command
//! per (attempt, command); nothing per socket or per Node generation.
//!
//! The run and its commit are a task of their own: a caller that stops waiting (the bridge's RPC
//! deadline answers `omp_bridge_rpc_timeout`) does not stop the command, whose evidence is still
//! committed, as Node's handler runs on (`ompBridge.ts` 1864-1873). Only killing or restarting
//! the QA session and closing the folder abort it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use pa_domain::company::engine::{ApprovedCommand, approved_verification_command};
use pa_domain::company::session_log::SessionLogInput;
use pa_domain::company::state::CompanyError;
use pa_domain::company::verification::{
    ApprovedVerificationRun, VerificationArtifactStore, VerificationCommandOutcome,
    VerificationContext, VerificationStatus, run_verification_command,
};
use pa_domain::company::work_items::js::js_trim;
use pa_protocol::messages::{AttemptStatus, CompanySessionLogEntryKind, TaskStatus};
use serde_json::{Map, Value, json};

use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::{CsprngIds, Folder};
use crate::company::os_fs::OsFs;
use crate::company::prerequisite::check_declared_prerequisite;
use crate::company::rpc::{known_keys, read_string};
use crate::company::verify_proc::OsProcess;

/// `SESSION_LOG_OUTPUT_TAIL_BYTES`: how much of a command's output its log line shows.
const OUTPUT_TAIL_BYTES: f64 = 1200.0;

struct Entry {
    cancel: Arc<AtomicBool>,
    session_id: String,
}

/// The commands running in one folder (`verifications`), keyed `${attemptId}:${commandId}`.
#[derive(Default)]
pub struct Verifications(Mutex<HashMap<String, Entry>>);

impl std::fmt::Debug for Verifications {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Verifications")
            .field("running", &self.lock().len())
            .finish()
    }
}

impl Verifications {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `abortVerifications`: every running command is killed; an aborted run commits nothing.
    pub fn abort_all(&self) {
        for entry in self.lock().values() {
            entry.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// `abortVerificationsOfSession`: the commands one session started are killed.
    pub fn abort_session(&self, session_id: &str) {
        for entry in self.lock().values() {
            if entry.session_id == session_id {
                entry.cancel.store(true, Ordering::SeqCst);
            }
        }
    }
}

/// One registered run; dropping it unregisters the key, and aborts the run when it had not ended
/// (the runtime shutting down drops the task that owns it).
struct Running {
    folder: Arc<Folder>,
    key: String,
    cancel: Arc<AtomicBool>,
    ended: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.ended {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.folder.verifications.lock().remove(&self.key);
    }
}

/// What the checks before the run settled.
struct Plan {
    session_code: String,
    task_code: String,
    approved: ApprovedCommand,
}

fn fail(code: &str, message: String) -> Failure {
    Failure::new(code, message)
}

/// `assertLiveAttempt`: the attempt exists, belongs to the task, is its newest and runs.
fn live_attempt(
    state: &pa_domain::company::state::CompanyState,
    task: &pa_protocol::messages::Task,
    attempt_id: &str,
) -> Result<(), Failure> {
    let Some(attempt) = state.attempts.get(attempt_id) else {
        return Err(fail(
            "attempt_not_found",
            format!("Unknown attempt: {attempt_id}"),
        ));
    };
    if attempt.task_id != task.id {
        return Err(fail(
            "attempt_task_mismatch",
            format!(
                "Attempt {attempt_id} belongs to task {}, not {}.",
                attempt.task_id, task.code
            ),
        ));
    }
    if task.attempt_ids.last() != Some(&attempt.id) {
        return Err(fail(
            "stale_task_attempt",
            format!(
                "Attempt {attempt_id} is not the newest attempt of task {}.",
                task.code
            ),
        ));
    }
    if attempt.status != AttemptStatus::Running {
        return Err(fail(
            "attempt_not_running",
            format!(
                "Attempt {attempt_id} is {}, not running.",
                co::wire(&attempt.status)
            ),
        ));
    }
    Ok(())
}

/// The first half of `verifyTask`, under the queue: who may run what, then the run is registered.
async fn plan(
    folder: &Arc<Folder>,
    session_id: &str,
    run_epoch: i64,
    ids: (&str, &str, &str),
) -> Result<(Plan, Running), Failure> {
    let (task_id, attempt_id, command_id) = ids;
    let _turn = folder.coordinator.turn().await;
    let session = crate::company::results::role_session(folder, session_id, run_epoch, "qa")?;
    let plan = {
        let store = folder.store();
        let state = store.state();
        let Some(task) = state.tasks.get(task_id) else {
            return Err(fail("task_not_found", format!("Unknown task: {task_id}")));
        };
        if session.active_task_id.as_deref() != Some(task.id.as_str()) {
            return Err(fail(
                "task_not_active_for_session",
                format!(
                    "QA session {} is not reviewing task {}.",
                    session.code, task.code
                ),
            ));
        }
        if task.status != TaskStatus::Verifying {
            return Err(fail(
                "task_not_verifying",
                format!(
                    "Task {} is {}, not verifying.",
                    task.code,
                    co::wire(&task.status)
                ),
            ));
        }
        live_attempt(state, task, attempt_id)?;
        let Some(approved) = approved_verification_command(state, task, command_id) else {
            return Err(fail(
                "verification_command_not_approved",
                format!(
                    "Command {command_id} is not in an approved verification profile for task {}.",
                    task.code
                ),
            ));
        };
        Plan {
            session_code: session.code.clone(),
            task_code: task.code.clone(),
            approved,
        }
    };
    let key = format!("{attempt_id}:{command_id}");
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut running = folder.verifications.lock();
        if running.contains_key(&key) {
            return Err(fail(
                "verification_already_running",
                format!("Command {command_id} is already running for attempt {attempt_id}."),
            ));
        }
        running.insert(
            key.clone(),
            Entry {
                cancel: Arc::clone(&cancel),
                session_id: session.id.clone(),
            },
        );
    }
    let running = Running {
        folder: Arc::clone(folder),
        key,
        cancel,
        ended: false,
    };
    Ok((plan, running))
}

/// The folder's store as the runner's artifact sink, locked per write.
struct FolderArtifacts<'a>(&'a Folder);

impl VerificationArtifactStore for FolderArtifacts<'_> {
    fn write_artifact(
        &mut self,
        content: &[u8],
        content_type: &str,
    ) -> Result<String, CompanyError> {
        self.0.store().write_artifact(content, content_type)
    }
}

/// Runs the approved command off the async workers.
async fn execute(
    folder: &Arc<Folder>,
    approved: &ApprovedCommand,
    cancel: &Arc<AtomicBool>,
) -> Result<VerificationCommandOutcome, Failure> {
    let (folder, approved, cancel) = (Arc::clone(folder), approved.clone(), Arc::clone(cancel));
    tokio::task::spawn_blocking(move || {
        let root = PathBuf::from(&folder.path);
        let check = |requirement: &str| check_declared_prerequisite(requirement, &root);
        let mut store = FolderArtifacts(&folder);
        let mut process = OsProcess::new(cancel);
        let mut ids = CsprngIds;
        let mut context = VerificationContext {
            workspace_root: &root,
            fs: &OsFs,
            store: &mut store,
            process: &mut process,
            ids: &mut ids,
            max_timeout_seconds: None,
            max_capture_bytes: None,
            check_prerequisite: Some(&check),
        };
        run_verification_command(
            ApprovedVerificationRun {
                command: &approved.command,
                criterion_ids: &approved.criterion_ids,
                prerequisites: &approved.prerequisites,
            },
            &mut context,
        )
    })
    .await
    .map_err(|e| fail("company_command_failed", e.to_string()))?
    .map_err(|e| Failure::from(e.error))
}

/// The second half of `verifyTask`, under the queue: the evidence and the attempt in one commit,
/// unless the run was aborted or its session, attempt or task moved on meanwhile.
async fn record(
    folder: &Folder,
    plan: &Plan,
    ids: (&str, &str, &str),
    session_id: &str,
    run_epoch: i64,
    aborted: bool,
    outcome: &VerificationCommandOutcome,
) -> Result<(), Failure> {
    let (task_id, attempt_id, command_id) = ids;
    let _turn = folder.coordinator.turn().await;
    if aborted {
        return Err(fail(
            "verification_cancelled",
            format!("Command {command_id} was cancelled and recorded no evidence."),
        ));
    }
    let attempt = {
        let store = folder.store();
        let state = store.state();
        if state
            .sessions
            .get(session_id)
            .is_none_or(|s| s.run_epoch != run_epoch)
        {
            return Err(fail(
                "stale_run_epoch",
                format!(
                    "QA session {} moved to another run while the command executed.",
                    plan.session_code
                ),
            ));
        }
        let Some(attempt) = state
            .attempts
            .get(attempt_id)
            .filter(|a| a.status == AttemptStatus::Running)
        else {
            return Err(fail(
                "attempt_not_running",
                format!("Attempt {attempt_id} closed while the command executed."),
            ));
        };
        let moved = state.tasks.get(task_id).is_none_or(|task| {
            task.status != TaskStatus::Verifying || task.attempt_ids.last() != Some(&attempt.id)
        });
        if moved {
            return Err(fail(
                "stale_task_attempt",
                format!(
                    "Task {} moved on while the command executed.",
                    plan.task_code
                ),
            ));
        }
        attempt.clone()
    };
    let evidence = &outcome.evidence;
    let mut committed = attempt;
    committed.evidence_ids.push(evidence.id.clone());
    co::commit(
        folder,
        vec![
            co::put("evidence", &evidence.id, co::to_json(evidence))?,
            co::put("attempt", attempt_id, co::to_json(&committed))?,
        ],
    )
}

/// `outputTail`: the last bytes of a command's output as text; empty when there is nothing.
fn output_tail(folder: &Folder, artifact_id: Option<&str>) -> String {
    let Some(id) = artifact_id else {
        return String::new();
    };
    let store = folder.store();
    let Ok(head) = store.read_artifact(id, 0.0, 1.0) else {
        return String::new();
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "artifact sizes are far below 2^53"
    )]
    let offset = (head.total_bytes as f64 - OUTPUT_TAIL_BYTES).max(0.0);
    let Ok(page) = store.read_artifact(id, offset, OUTPUT_TAIL_BYTES) else {
        return String::new();
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(page.data_base64) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    js_trim(text.trim_start_matches('\u{FFFD}')).to_owned()
}

/// `logCommand`: the command line and its output's tail in the session's board log.
fn log_command(
    folder: &Folder,
    session_id: &str,
    run_epoch: i64,
    task_id: &str,
    command_id: &str,
    outcome: &VerificationCommandOutcome,
) {
    let evidence = folder
        .store()
        .state()
        .evidence
        .get(&outcome.evidence.id)
        .cloned();
    let (line, tail) = match &evidence {
        None => (
            format!("Lệnh {command_id} bị chặn trước khi chạy."),
            String::new(),
        ),
        Some(evidence) => {
            let line = std::iter::once(evidence.command.executable.as_str())
                .chain(evidence.command.argv.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            let mut tail = output_tail(folder, evidence.stdout_artifact_id.as_deref());
            if tail.is_empty() {
                tail = output_tail(folder, evidence.stderr_artifact_id.as_deref());
            }
            (line, tail)
        }
    };
    let text = if tail.is_empty() {
        line
    } else {
        format!("{line}\n{tail}")
    };
    let mut entry = SessionLogInput::new(CompanySessionLogEntryKind::Command, run_epoch, &text);
    entry.ok = Some(outcome.status == VerificationStatus::Passed);
    entry.exit_code = outcome.evidence.exit_code;
    entry.task_id = Some(task_id.to_owned());
    folder.runs.log(folder).record(session_id, entry);
}

/// `runVerificationCommand` for the run of `session_id` at `run_epoch`.
///
/// # Errors
/// `company_payload_unknown_field`, `company_payload_invalid`; the coordinator's refusals
/// (`company_role_forbidden`, `stale_run_epoch`, `task_not_found`,
/// `task_not_active_for_session`, `task_not_verifying`, `attempt_not_found`,
/// `attempt_task_mismatch`, `stale_task_attempt`, `attempt_not_running`,
/// `verification_command_not_approved`, `verification_already_running`,
/// `verification_cancelled`); the runner's (`verification_*`).
pub async fn company_verify(
    folder: &Arc<Folder>,
    session_id: &str,
    run_epoch: i64,
    payload: &Map<String, Value>,
) -> Result<Value, Failure> {
    known_keys(payload, &["taskId", "attemptId", "commandId"])?;
    let (Some(task_id), Some(attempt_id), Some(command_id)) = (
        read_string(payload, "taskId"),
        read_string(payload, "attemptId"),
        read_string(payload, "commandId"),
    ) else {
        return Err(fail(
            "company_payload_invalid",
            "taskId, attemptId and commandId are required to run a verification command."
                .to_owned(),
        ));
    };
    let (plan, running) = plan(
        folder,
        session_id,
        run_epoch,
        (task_id, attempt_id, command_id),
    )
    .await?;
    let owned = RunIds {
        session: session_id.to_owned(),
        task: task_id.to_owned(),
        attempt: attempt_id.to_owned(),
        command: command_id.to_owned(),
    };
    tokio::spawn(finish(Arc::clone(folder), plan, running, owned, run_epoch))
        .await
        .map_err(|e| fail("company_command_failed", e.to_string()))?
}

/// The ids of one run, owned by its task.
struct RunIds {
    session: String,
    task: String,
    attempt: String,
    command: String,
}

/// The run, its commit and its log line; the second half of `verifyTask`.
async fn finish(
    folder: Arc<Folder>,
    plan: Plan,
    mut running: Running,
    owned: RunIds,
    run_epoch: i64,
) -> Result<Value, Failure> {
    let RunIds {
        session: session_id,
        task: task_id,
        attempt: attempt_id,
        command: command_id,
    } = &owned;
    let outcome = execute(&folder, &plan.approved, &running.cancel).await;
    running.ended = true;
    let aborted = running.cancel.load(Ordering::SeqCst);
    drop(running);
    let outcome = outcome?;
    let ids = (task_id.as_str(), attempt_id.as_str(), command_id.as_str());
    record(
        &folder, &plan, ids, session_id, run_epoch, aborted, &outcome,
    )
    .await?;
    log_command(
        &folder, session_id, run_epoch, task_id, command_id, &outcome,
    );
    let mut answer = json!({
        "status": outcome.status.as_str(),
        "evidenceId": outcome.evidence.id,
        "criterionIds": plan.approved.criterion_ids,
        "reason": outcome.reason,
    });
    if let Some(code) = outcome.evidence.exit_code {
        answer["exitCode"] = json!(code);
    }
    Ok(answer)
}
