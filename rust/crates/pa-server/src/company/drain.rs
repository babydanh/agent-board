//! `drainDispatch` + `startTaskAttempt` (`companyRuntime.ts` 2101-2181): every approved or
//! running Contract is planned from the canonical task rows, and each task the scheduler hands
//! out starts one attempt on a worker session whose run gets the role brief with the task's ids.
//!
//! Scope: called by [`crate::company::runs::Runs::request_dispatch`], one pass at a time per
//! folder; nothing here outlives the pass.

use std::sync::Arc;

use pa_protocol::messages::{Contract, ContractStatus};
use serde_json::json;

use crate::company::briefs;
use crate::company::chat;
use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::Folder;

/// One dispatch pass.
///
/// # Errors
/// The first task that could not start (its lock and leases already given back).
pub(crate) async fn drain(folder: &Arc<Folder>) -> Result<(), Failure> {
    let (contracts, sessions) = {
        let _turn = folder.coordinator.turn().await;
        let store = folder.store();
        let state = store.state();
        // The Contract embeds its tasks at the status it was approved with; the task rows are
        // the authority for status, the embedded copy supplies the shape.
        let contracts: Vec<Contract> = state
            .contracts
            .values()
            .filter(|c| matches!(c.status, ContractStatus::Approved | ContractStatus::Running))
            .map(|contract| {
                let mut live = contract.clone();
                for task in &mut live.tasks {
                    if let Some(row) = state.tasks.get(&task.id) {
                        task.clone_from(row);
                    }
                }
                live
            })
            .collect();
        (
            contracts,
            state.sessions.values().cloned().collect::<Vec<_>>(),
        )
    };
    for contract in contracts {
        let plan = folder
            .runs
            .with_scheduler(folder, |scheduler| scheduler.plan(&contract, &sessions));
        for task_id in plan.dispatch {
            // Node leaves a task that failed to start holding its lock; here it goes back.
            if let Err(error) = start_task_attempt(folder, &task_id).await {
                folder.runs.release_task(&task_id);
                return Err(error);
            }
        }
    }
    Ok(())
}

/// `startTaskAttempt`.
async fn start_task_attempt(folder: &Arc<Folder>, task_id: &str) -> Result<(), Failure> {
    let Some(task) = folder.store().state().tasks.get(task_id).cloned() else {
        return Ok(());
    };
    let Some(session) = chat::acquire_worker(folder, &task).await? else {
        return Ok(());
    };
    let attempt_id = crate::discovery::random_uuid()
        .map_err(|e| Failure::new("company_command_failed", e.to_string()))?;
    let now = co::now();
    let mut attempts = task.attempt_ids.clone();
    attempts.push(attempt_id.clone());
    let mut task_row = co::to_json(&task);
    task_row["sessionId"] = json!(session.id);
    task_row["status"] = json!("running");
    task_row["attemptIds"] = json!(attempts);
    task_row["routeReason"] = json!(format!("đã được phân phối tới {}", session.code));
    let attempt = json!({
        "id": attempt_id, "taskId": task.id, "sessionId": session.id, "runEpoch": session.run_epoch,
        "startedAt": now, "status": "running", "changes": [], "evidenceIds": [],
    });
    let mut session_row = co::to_json(&session);
    session_row["activeTaskId"] = json!(task.id);
    session_row["status"] = json!("busy");
    session_row["lastUsedAt"] = json!(now);
    let assigned = {
        let _turn = folder.coordinator.turn().await;
        co::commit(
            folder,
            vec![
                co::put("task", &task.id, task_row)?,
                co::put("attempt", &attempt_id, attempt)?,
                co::put("session", &session.id, session_row)?,
            ],
        )?;
        folder.store().state().sessions.get(&session.id).cloned()
    };
    let Some(assigned) = assigned else {
        return Ok(());
    };
    // The tool call needs both ids, so the instruction names both.
    let instruction = format!(
        "Implement task {} (task id {}, attempt id {attempt_id}): {}. Report the outcome with company_task_result.",
        task.code, task.id, task.title
    );
    let text = briefs::compose(folder, &assigned, &instruction)?;
    let dist_dir = folder.runs.dist_dir();
    folder
        .runs
        .dispatch(folder, &assigned.id, &text, "prompt", &[], &dist_dir)
        .await
}
