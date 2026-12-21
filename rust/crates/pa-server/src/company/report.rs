//! `company_report`: the run's result, assembled from evidence (`companyReport.ts`
//! `buildCompanyReport`; `companyRuntime.ts` 3399-3434 `publishReport`).
//!
//! A requirement is `satisfied` only when every task covering it is done and every required
//! criterion mapped to those tasks has a command that exited 0; nothing planned for it is
//! `blocked`; failing evidence or a failed attempt makes it `failed`. Related files come from the
//! attempts' recorded changes, not from prose. Everything comes from `CompanyState`, so a report
//! can be rebuilt after a crash.
//!
//! Deliberate deviation from Node (which reads `contract.tasks`): the tasks are the canonical task
//! rows of the Contract's tasks (`live_tasks`), as `drainDispatch` does (companyRuntime.ts:
//! 2111-2118); the embedded copies keep their approval-time status and attempt ids, so Node refuses
//! every report and cites no attempt.
//!
//! Scope: per call; nothing is kept.

use std::collections::{BTreeMap, HashMap, HashSet};

use pa_domain::company::engine::{approved_commands_by_criterion, evaluate_verification};
use pa_domain::company::state::CompanyState;
use pa_protocol::messages::{
    AcceptanceCriterion, Attempt, AttemptStatus, Contract, Requirement, Task, TaskStatus,
    VerificationEvidence,
};
use serde_json::{Map, Value, json};

use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::rpc::{known_keys, read_string};

/// Unique values in first-seen order (a JS `Set`).
fn push_unique(into: &mut Vec<String>, seen: &mut HashSet<String>, value: &str) {
    if seen.insert(value.to_owned()) {
        into.push(value.to_owned());
    }
}

/// `evidenceForAttempts`: the attempts of `tasks`, their evidence ids (deduplicated) and the
/// evidence records that exist.
fn evidence_for<'a>(
    state: &'a CompanyState,
    tasks: &[&Task],
) -> (Vec<&'a Attempt>, Vec<&'a VerificationEvidence>, Vec<String>) {
    let attempts: Vec<&Attempt> = tasks
        .iter()
        .flat_map(|task| task.attempt_ids.iter())
        .filter_map(|id| state.attempts.get(id))
        .collect();
    let (mut ids, mut seen) = (Vec::new(), HashSet::new());
    for attempt in &attempts {
        for id in &attempt.evidence_ids {
            push_unique(&mut ids, &mut seen, id);
        }
    }
    let evidence = ids.iter().filter_map(|id| state.evidence.get(id)).collect();
    (attempts, evidence, ids)
}

/// The Contract's tasks as their canonical rows; the embedded copy stands in for a missing row
/// or a row of another Contract.
pub(crate) fn live_tasks(state: &CompanyState, contract: &Contract) -> Vec<Task> {
    contract
        .tasks
        .iter()
        .map(|task| {
            let row = state.tasks.get(&task.id);
            row.filter(|row| row.contract_id == contract.id)
                .unwrap_or(task)
                .clone()
        })
        .collect()
}

/// `summariseRequirement`.
fn summarise(
    state: &CompanyState,
    contract: &Contract,
    tasks: &[Task],
    requirement: &Requirement,
    commands: &BTreeMap<String, Vec<String>>,
) -> Value {
    let covering: Vec<&Task> = tasks
        .iter()
        .filter(|task| task.requirement_ids.contains(&requirement.id))
        .collect();
    let attempt_ids: Vec<&String> = covering.iter().flat_map(|t| t.attempt_ids.iter()).collect();
    let (attempts, evidence, evidence_ids) = evidence_for(state, &covering);
    let entry = |task_ids: Vec<&String>, result: &str| {
        json!({
            "requirementId": requirement.id, "taskIds": task_ids, "attemptIds": attempt_ids,
            "evidenceIds": evidence_ids, "result": result,
        })
    };
    // "Nothing planned for it" is blocked, never satisfied.
    if covering.is_empty() {
        return entry(Vec::new(), "blocked");
    }
    let wanted: HashSet<&String> = covering.iter().flat_map(|t| t.acceptance.iter()).collect();
    let criteria: Vec<&AcceptanceCriterion> = contract
        .acceptance
        .iter()
        .filter(|criterion| wanted.contains(&criterion.id))
        .collect();
    let verdict = evaluate_verification(&criteria, commands, &evidence);
    let any_failed = attempts.iter().any(|a| a.status == AttemptStatus::Failed);
    let unproven = criteria.iter().any(|c| c.required) && !verdict.passed;
    let result = if unproven || any_failed {
        "failed"
    } else if covering.iter().all(|t| t.status == TaskStatus::Done) {
        "satisfied"
    } else {
        "in_progress"
    };
    entry(covering.iter().map(|t| &t.id).collect(), result)
}

/// `buildCompanyReport`.
///
/// # Errors
/// `contract_not_found`.
pub fn build_company_report(
    state: &CompanyState,
    contract_id: &str,
    commands: &BTreeMap<String, Vec<String>>,
) -> Result<Value, Failure> {
    let Some(contract) = state.contracts.get(contract_id) else {
        return Err(Failure::new(
            "contract_not_found",
            format!("Unknown contract: {contract_id}"),
        ));
    };
    let tasks = live_tasks(state, contract);
    let requirements: Vec<Value> = contract
        .requirements
        .iter()
        .map(|requirement| summarise(state, contract, &tasks, requirement, commands))
        .collect();
    // A JS Map keyed `${kind}:${path}`: the first position, the last value.
    let (mut changes, mut at): (Vec<Value>, HashMap<String, usize>) = (Vec::new(), HashMap::new());
    let (mut evidence_ids, mut seen_evidence) = (Vec::new(), HashSet::new());
    let (mut session_ids, mut seen_sessions) = (Vec::new(), HashSet::new());
    for task in &tasks {
        if let Some(session) = &task.session_id {
            push_unique(&mut session_ids, &mut seen_sessions, session);
        }
        for attempt in task
            .attempt_ids
            .iter()
            .filter_map(|id| state.attempts.get(id))
        {
            for change in &attempt.changes {
                let key = format!("{}:{}", co::wire(&change.kind), change.path);
                let value = co::to_json(change);
                if let Some(&index) = at.get(&key) {
                    changes[index] = value;
                } else {
                    at.insert(key, changes.len());
                    changes.push(value);
                }
            }
            for id in &attempt.evidence_ids {
                push_unique(&mut evidence_ids, &mut seen_evidence, id);
            }
        }
    }
    let sessions: Vec<Value> = session_ids
        .iter()
        .filter_map(|id| state.sessions.get(id))
        .map(|session| {
            let mut summary = json!({
                "sessionId": session.id, "role": session.role, "requestedModel": session.requested_model,
                "runEpoch": session.run_epoch, "status": session.status,
            });
            if let Some(model) = &session.effective_model {
                summary["effectiveModel"] = json!(model);
            }
            summary
        })
        .collect();
    let usage: Vec<Value> = session_ids
        .iter()
        .flat_map(|id| state.usage_index.get(id).into_iter().flatten())
        .map(co::to_json)
        .collect();
    Ok(json!({
        "contractId": contract_id,
        "revision": contract.revision,
        "requirements": requirements,
        "relatedChanges": changes,
        "verificationEvidenceIds": evidence_ids,
        "advisorNotes": [],
        "usage": usage,
        "sessions": sessions,
    }))
}

fn refused(code: &str, message: &str) -> Failure {
    Failure::new(code, message)
}

/// `publishReport`: the report of a Contract whose tasks are all done, committed as its
/// `report` entity.
///
/// # Errors
/// `company_payload_unknown_field`, `company_payload_invalid`, `contract_not_found`,
/// `contract_incomplete`; the commit's failure.
pub async fn publish_report(
    folder: &Folder,
    payload: &Map<String, Value>,
) -> Result<Value, Failure> {
    known_keys(payload, &["contractId"])?;
    let Some(contract_id) = read_string(payload, "contractId") else {
        return Err(refused(
            "company_payload_invalid",
            "contractId is required for a report.",
        ));
    };
    let _turn = folder.coordinator.turn().await;
    let report = {
        let store = folder.store();
        let state = store.state();
        let Some(contract) = state.contracts.get(contract_id) else {
            return Err(Failure::new(
                "contract_not_found",
                format!("Unknown contract: {contract_id}."),
            ));
        };
        // Deviation from Node (contract.tasks): the live rows decide, see the module doc.
        let tasks = live_tasks(state, contract);
        if tasks.iter().any(|t| t.status != TaskStatus::Done) {
            return Err(refused(
                "contract_incomplete",
                "A report can only be published for a Contract whose tasks are all done.",
            ));
        }
        let mut commands = BTreeMap::new();
        for task in &tasks {
            commands.extend(approved_commands_by_criterion(state, task));
        }
        build_company_report(state, contract_id, &commands)?
    };
    let revision = report["revision"].clone();
    co::commit(folder, vec![co::put("report", contract_id, report)?])?;
    Ok(json!({ "accepted": true, "contractId": contract_id, "revision": revision }))
}
