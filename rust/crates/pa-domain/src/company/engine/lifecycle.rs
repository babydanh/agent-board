//! Prompt submission, contract approval, attempt start and attempt outcome.

use std::collections::BTreeMap;

use pa_protocol::messages::{
    AcceptanceCriterion, Attempt, AttemptStatus, CompanyPrompt, ContractStatus, SubmitPromptInput,
    TaskStatus, VerificationEvidence,
};

use super::{
    EngineEvent, EngineResult, IdSource, PREVIEW_MAX_GRAPHEMES, build_preview,
    evaluate_verification, fragment_prompt, next_attempt_outcome, put_attempt, put_contract,
    put_evidence, put_prompt, put_task, single, wire_name,
};
use crate::company::contract::validate_contract;
use crate::company::state::{CompanyError, CompanyState};

/// One submitted prompt whose body is already stored as an artifact.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptSubmission {
    /// What the user sent.
    pub prompt: SubmitPromptInput,
    /// Artifact holding the raw text.
    pub raw_text_artifact_id: String,
    /// ISO timestamp of the submission.
    pub now: String,
}

/// The start of one attempt at a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptStart {
    /// Task to start.
    pub task_id: String,
    /// Session that runs it.
    pub session_id: String,
    /// Run epoch of that session.
    pub run_epoch: i64,
    /// Id of the new attempt.
    pub attempt_id: String,
    /// ISO timestamp.
    pub now: String,
    /// The journal record to write.
    pub new_event: EngineEvent,
}

/// The evidence an attempt closes with.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptOutcome {
    /// Attempt to close.
    pub attempt_id: String,
    /// Criterion id to the ids of the commands that may prove it.
    pub criterion_commands: BTreeMap<String, Vec<String>>,
    /// The runs, stored with the outcome.
    pub evidence: Vec<VerificationEvidence>,
    /// ISO timestamp.
    pub now: String,
    /// The journal record to write.
    pub new_event: EngineEvent,
}

/// `createPromptSubmission`: store one prompt; the snapshot keeps only its preview and fragment
/// offsets. Ids are drawn in Node's order: prompt, fragments, event.
pub fn create_prompt_submission(
    state: &CompanyState,
    submission: &PromptSubmission,
    ids: &mut impl IdSource,
) -> EngineResult {
    let input = &submission.prompt;
    let id = ids.next_id();
    let prompt = CompanyPrompt {
        id: id.clone(),
        raw_text_artifact_id: submission.raw_text_artifact_id.clone(),
        preview: build_preview(&input.text, PREVIEW_MAX_GRAPHEMES),
        created_at: submission.now.clone(),
        fragments: fragment_prompt(&input.text, ids),
        attachments: input.attachments.clone(),
        target_contract_id: input.target_contract_id.clone(),
        target_session_id: input.target_session_id.clone(),
        routing_reason: None,
    };
    let event_id = ids.next_id();
    single(
        state,
        &event_id,
        &submission.now,
        vec![put_prompt(&id, prompt)],
    )
}

/// `approveContract`: approve one revision, running the same validation the scheduler relies on.
///
/// # Errors
/// `contract_not_found`, `company_revision_conflict`, `contract_not_awaiting_approval`, or
/// `contract_invalid` with every validation message.
pub fn approve_contract(
    state: &CompanyState,
    contract_id: &str,
    revision: i64,
    now: &str,
    ids: &mut impl IdSource,
) -> Result<EngineResult, CompanyError> {
    let contract = state.contracts.get(contract_id).ok_or_else(|| {
        CompanyError::new(
            "contract_not_found",
            format!("Unknown contract: {contract_id}"),
        )
    })?;
    let code = &contract.code;
    if contract.revision != revision {
        return Err(CompanyError::new(
            "company_revision_conflict",
            format!(
                "Contract {code} is at revision {}, not {revision}.",
                contract.revision
            ),
        ));
    }
    if contract.status != ContractStatus::AwaitingApproval {
        return Err(CompanyError::new(
            "contract_not_awaiting_approval",
            format!(
                "Contract {code} is {}, not awaiting approval.",
                wire_name(&contract.status)
            ),
        ));
    }
    let validation = validate_contract(contract);
    if !validation.ok {
        let messages: Vec<&str> = validation
            .issues
            .iter()
            .map(|i| i.message.as_str())
            .collect();
        return Err(CompanyError::new(
            "contract_invalid",
            format!("Hợp đồng {code} còn thiếu: {}", messages.join(" ")),
        ));
    }
    let mut approved = contract.clone();
    approved.status = ContractStatus::Approved;
    let event_id = ids.next_id();
    Ok(single(
        state,
        &event_id,
        now,
        vec![put_contract(contract_id, approved)],
    ))
}

/// `startTaskAttempt`: the attempt record and the task's new status land in one event, and the
/// task's attempt list only grows.
///
/// # Errors
/// `task_not_found`, or `task_not_runnable` unless the task is planned or ready.
pub fn start_task_attempt(
    state: &CompanyState,
    start: &AttemptStart,
) -> Result<EngineResult, CompanyError> {
    let task = state.tasks.get(&start.task_id).ok_or_else(|| {
        CompanyError::new("task_not_found", format!("Unknown task: {}", start.task_id))
    })?;
    if !matches!(task.status, TaskStatus::Planned | TaskStatus::Ready) {
        return Err(CompanyError::new(
            "task_not_runnable",
            format!("Task {} is {}.", task.code, wire_name(&task.status)),
        ));
    }
    let attempt = Attempt {
        id: start.attempt_id.clone(),
        task_id: task.id.clone(),
        session_id: start.session_id.clone(),
        run_epoch: start.run_epoch,
        started_at: start.now.clone(),
        ended_at: None,
        status: AttemptStatus::Running,
        changes: Vec::new(),
        evidence_ids: Vec::new(),
        qa_verdict: None,
        judge_verdict: None,
        error: None,
    };
    let mut updated = task.clone();
    updated.status = TaskStatus::Running;
    updated.attempt_ids.push(start.attempt_id.clone());
    Ok(single(
        state,
        &start.new_event.id,
        &start.now,
        vec![
            put_attempt(&start.attempt_id, attempt),
            put_task(&task.id, updated),
        ],
    ))
}

/// `recordAttemptOutcome`: close an attempt from its evidence; a failure asks for one more
/// bounded repair or fails the task.
///
/// # Errors
/// `attempt_not_found`, `task_not_found`, or `task_has_no_acceptance` when nothing could prove
/// the task (an empty verdict would pass vacuously).
pub fn record_attempt_outcome(
    state: &CompanyState,
    outcome: &AttemptOutcome,
) -> Result<EngineResult, CompanyError> {
    let attempt = state.attempts.get(&outcome.attempt_id).ok_or_else(|| {
        CompanyError::new(
            "attempt_not_found",
            format!("Unknown attempt: {}", outcome.attempt_id),
        )
    })?;
    let task = state.tasks.get(&attempt.task_id).ok_or_else(|| {
        CompanyError::new(
            "task_not_found",
            format!("Unknown task: {}", attempt.task_id),
        )
    })?;
    let criteria: Vec<&AcceptanceCriterion> = super::task_acceptance_criteria(state, task);
    if criteria.is_empty() {
        return Err(CompanyError::new(
            "task_has_no_acceptance",
            format!(
                "Task {} has no acceptance criteria, so it cannot be verified.",
                task.code
            ),
        ));
    }
    let evidence: Vec<&VerificationEvidence> = outcome.evidence.iter().collect();
    let verdict = evaluate_verification(&criteria, &outcome.criterion_commands, &evidence);
    let next_status = if verdict.passed {
        TaskStatus::Done
    } else {
        next_attempt_outcome(task.attempt_ids.len()).status
    };
    let mut closed = attempt.clone();
    closed.ended_at = Some(outcome.now.clone());
    closed.status = if verdict.passed {
        AttemptStatus::Passed
    } else {
        AttemptStatus::Failed
    };
    closed.evidence_ids = verdict
        .criteria
        .iter()
        .flat_map(|entry| entry.evidence_ids.iter().cloned())
        .collect();
    let mut updated = task.clone();
    updated.status = next_status;
    let mut changes = vec![put_attempt(&attempt.id, closed)];
    changes.extend(
        outcome
            .evidence
            .iter()
            .map(|entry| put_evidence(&entry.id, entry.clone())),
    );
    changes.push(put_task(&task.id, updated));
    Ok(single(state, &outcome.new_event.id, &outcome.now, changes))
}
