//! Delivery: the Worker result, the QA verdict and the Judge verdict, judged against the server's
//! own evidence.

use std::collections::BTreeMap;

use pa_protocol::messages::{
    AcceptanceCriterion, Attempt, AttemptStatus, Task, TaskStatus, VerificationCommand,
    VerificationEvidence, WorkspaceChange,
};
use serde_json::{Map, Value};

use super::{
    EngineEvent, EngineResult, VerificationVerdict, evaluate_verification, next_attempt_outcome,
    put_attempt, put_task, single, wire_name,
};
use crate::company::state::{CompanyError, CompanyState};

/// What a Worker reports it changed.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerTaskResult {
    /// Task the result is for.
    pub task_id: String,
    /// Attempt the result is for.
    pub attempt_id: String,
    /// Reporting session.
    pub session_id: String,
    /// Its run epoch.
    pub run_epoch: i64,
    /// The changes.
    pub changes: Vec<WorkspaceChange>,
    /// ISO timestamp.
    pub now: String,
    /// The journal record to write.
    pub new_event: EngineEvent,
}

/// A reviewer's call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewVerdictKind {
    /// The work is proven.
    Pass,
    /// The work needs a repair.
    Fail,
}

impl ReviewVerdictKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
        }
    }
}

/// A QA or Judge verdict on one attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerVerdict {
    /// Task under review.
    pub task_id: String,
    /// Attempt under review.
    pub attempt_id: String,
    /// Reviewing session.
    pub session_id: String,
    /// Its run epoch.
    pub run_epoch: i64,
    /// Pass or fail.
    pub verdict: ReviewVerdictKind,
    /// Evidence the reviewer cites.
    pub evidence_ids: Vec<String>,
    /// Criteria the reviewer judged.
    pub criterion_ids: Vec<String>,
    /// Free notes.
    pub notes: Vec<String>,
    /// ISO timestamp.
    pub now: String,
    /// The journal record to write.
    pub new_event: EngineEvent,
}

/// One approved command plus the criteria its evidence may serve.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovedCommand {
    /// The command.
    pub command: VerificationCommand,
    /// The task's criteria the profile claims.
    pub criterion_ids: Vec<String>,
    /// The profile's prerequisites.
    pub prerequisites: Vec<String>,
    /// The settings key of the profile.
    pub profile_id: String,
}

/// `taskAcceptanceCriteria`: the task's criteria, taken from its own Contract.
#[must_use]
pub fn task_acceptance_criteria<'a>(
    state: &'a CompanyState,
    task: &Task,
) -> Vec<&'a AcceptanceCriterion> {
    state
        .contracts
        .get(&task.contract_id)
        .map_or_else(Vec::new, |contract| {
            contract
                .acceptance
                .iter()
                .filter(|criterion| task.acceptance.contains(&criterion.id))
                .collect()
        })
}

/// `approvedCommandsByCriterion`: only a profile claiming one of THIS task's criteria
/// contributes, so another Contract's profile is no shortcut around this task's evidence.
#[must_use]
pub fn approved_commands_by_criterion(
    state: &CompanyState,
    task: &Task,
) -> BTreeMap<String, Vec<String>> {
    let mut commands: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for profile in state.settings.verification_profiles.values() {
        for criterion_id in profile
            .criterion_ids
            .iter()
            .filter(|id| task.acceptance.contains(id))
        {
            let ids = commands.entry(criterion_id.clone()).or_default();
            for command in &profile.commands {
                if !ids.contains(&command.id) {
                    ids.push(command.id.clone());
                }
            }
        }
    }
    commands
}

/// `approvedVerificationCommand`: the first profile (in key order) that claims one of the task's
/// criteria and has the command.
#[must_use]
pub fn approved_verification_command(
    state: &CompanyState,
    task: &Task,
    command_id: &str,
) -> Option<ApprovedCommand> {
    state
        .settings
        .verification_profiles
        .iter()
        .find_map(|(profile_id, profile)| {
            let criterion_ids: Vec<String> = profile
                .criterion_ids
                .iter()
                .filter(|id| task.acceptance.contains(id))
                .cloned()
                .collect();
            if criterion_ids.is_empty() {
                return None;
            }
            let command = profile.commands.iter().find(|c| c.id == command_id)?;
            Some(ApprovedCommand {
                command: command.clone(),
                criterion_ids,
                prerequisites: profile.prerequisites.clone(),
                profile_id: profile_id.clone(),
            })
        })
}

/// `evaluateTaskEvidence`: only evidence recorded against THIS attempt counts.
#[must_use]
pub fn evaluate_task_evidence(
    state: &CompanyState,
    task: &Task,
    attempt: &Attempt,
) -> VerificationVerdict {
    let criteria = task_acceptance_criteria(state, task);
    if criteria.is_empty() {
        return VerificationVerdict {
            passed: false,
            criteria: Vec::new(),
            issues: vec![format!(
                "Task {} has no acceptance criteria, so it cannot be verified.",
                task.code
            )],
        };
    }
    let evidence: Vec<&VerificationEvidence> = attempt
        .evidence_ids
        .iter()
        .filter_map(|id| state.evidence.get(id))
        .collect();
    evaluate_verification(
        &criteria,
        &approved_commands_by_criterion(state, task),
        &evidence,
    )
}

/// A closed attempt can never be reopened, and a newer attempt always wins.
fn assert_live_attempt<'a>(
    state: &'a CompanyState,
    task_id: &str,
    attempt_id: &str,
) -> Result<(&'a Task, &'a Attempt), CompanyError> {
    let task = state
        .tasks
        .get(task_id)
        .ok_or_else(|| CompanyError::new("task_not_found", format!("Unknown task: {task_id}")))?;
    let attempt = state.attempts.get(attempt_id).ok_or_else(|| {
        CompanyError::new(
            "attempt_not_found",
            format!("Unknown attempt: {attempt_id}"),
        )
    })?;
    if attempt.task_id != task.id {
        return Err(CompanyError::new(
            "attempt_task_mismatch",
            format!(
                "Attempt {attempt_id} belongs to task {}, not {}.",
                attempt.task_id, task.id
            ),
        ));
    }
    if task.attempt_ids.last() != Some(&attempt.id) {
        return Err(CompanyError::new(
            "stale_task_attempt",
            format!(
                "Attempt {attempt_id} is not the newest attempt of task {}.",
                task.code
            ),
        ));
    }
    if attempt.status != AttemptStatus::Running {
        return Err(CompanyError::new(
            "attempt_not_running",
            format!(
                "Attempt {attempt_id} is {}, not running.",
                wire_name(&attempt.status)
            ),
        ));
    }
    Ok((task, attempt))
}

/// `recordTaskResult`: the change list and the move to `verifying` land in one event.
///
/// # Errors
/// The live-attempt codes (`task_not_found`, `attempt_not_found`, `attempt_task_mismatch`,
/// `stale_task_attempt`, `attempt_not_running`), then `stale_run_epoch`, `task_not_running`
/// and `task_result_already_recorded`.
pub fn record_task_result(
    state: &CompanyState,
    input: &WorkerTaskResult,
) -> Result<EngineResult, CompanyError> {
    let (task, attempt) = assert_live_attempt(state, &input.task_id, &input.attempt_id)?;
    if attempt.session_id != input.session_id || attempt.run_epoch != input.run_epoch {
        return Err(CompanyError::new(
            "stale_run_epoch",
            format!(
                "Attempt {} belongs to session {} at epoch {}, not {} at {}.",
                attempt.id,
                attempt.session_id,
                attempt.run_epoch,
                input.session_id,
                input.run_epoch
            ),
        ));
    }
    if task.status != TaskStatus::Running {
        return Err(CompanyError::new(
            "task_not_running",
            format!(
                "Task {} is {}, not running.",
                task.code,
                wire_name(&task.status)
            ),
        ));
    }
    if !attempt.changes.is_empty() {
        return Err(CompanyError::new(
            "task_result_already_recorded",
            format!("Attempt {} already reported a result.", attempt.id),
        ));
    }
    let mut reported = attempt.clone();
    reported.changes.clone_from(&input.changes);
    let mut verifying = task.clone();
    verifying.status = TaskStatus::Verifying;
    Ok(single(
        state,
        &input.new_event.id,
        &input.now,
        vec![
            put_attempt(&attempt.id, reported),
            put_task(&task.id, verifying),
        ],
    ))
}

/// Error codes a reviewer's references fail with.
struct ReviewCodes {
    evidence: &'static str,
    criterion: &'static str,
}

const QA_CODES: ReviewCodes = ReviewCodes {
    evidence: "qa_evidence_unknown",
    criterion: "qa_criterion_unknown",
};
const JUDGE_CODES: ReviewCodes = ReviewCodes {
    evidence: "judge_evidence_unknown",
    criterion: "judge_criterion_unknown",
};

fn assert_reviewer_references(
    state: &CompanyState,
    input: &ReviewerVerdict,
    codes: &ReviewCodes,
    task: &Task,
    attempt: &Attempt,
) -> Result<(), CompanyError> {
    if task.status != TaskStatus::Verifying {
        return Err(CompanyError::new(
            "task_not_verifying",
            format!(
                "Task {} is {}, not verifying.",
                task.code,
                wire_name(&task.status)
            ),
        ));
    }
    if let Some(id) = input
        .evidence_ids
        .iter()
        .find(|id| !attempt.evidence_ids.contains(id) || !state.evidence.contains_key(*id))
    {
        return Err(CompanyError::new(
            codes.evidence,
            format!(
                "Evidence {id} was not recorded against attempt {}.",
                attempt.id
            ),
        ));
    }
    if let Some(id) = input
        .criterion_ids
        .iter()
        .find(|id| !task.acceptance.contains(id))
    {
        return Err(CompanyError::new(
            codes.criterion,
            format!("Criterion {id} is not part of task {}.", task.code),
        ));
    }
    Ok(())
}

/// A pass is earned from the server's own evidence: every required criterion needs a command that
/// exited 0, and every cited piece of evidence has to be such a run.
fn assert_passing_evidence(
    state: &CompanyState,
    task: &Task,
    attempt: &Attempt,
    input: &ReviewerVerdict,
    code: &'static str,
) -> Result<(), CompanyError> {
    let verdict = evaluate_task_evidence(state, task, attempt);
    if !verdict.passed {
        let message = if verdict.issues.is_empty() {
            "Không có tiêu chí nghiệm thu bắt buộc nào có bằng chứng đạt.".to_owned()
        } else {
            verdict.issues.join(" ")
        };
        return Err(CompanyError::new(code, message));
    }
    let failing: Vec<&str> = input
        .evidence_ids
        .iter()
        .filter(|id| state.evidence.get(*id).and_then(|e| e.exit_code) != Some(0))
        .map(String::as_str)
        .collect();
    if !failing.is_empty() {
        return Err(CompanyError::new(
            code,
            format!("Cited evidence did not exit 0: {}.", failing.join(", ")),
        ));
    }
    Ok(())
}

/// The record stored on the attempt (`qaVerdict` / `judgeVerdict`).
fn verdict_record(input: &ReviewerVerdict) -> Map<String, Value> {
    let strings = |values: &[String]| Value::from(values.to_vec());
    Map::from_iter([
        ("verdict".to_owned(), Value::from(input.verdict.as_str())),
        (
            "sessionId".to_owned(),
            Value::from(input.session_id.as_str()),
        ),
        ("runEpoch".to_owned(), Value::from(input.run_epoch)),
        ("evidenceIds".to_owned(), strings(&input.evidence_ids)),
        ("criterionIds".to_owned(), strings(&input.criterion_ids)),
        ("notes".to_owned(), strings(&input.notes)),
        ("decidedAt".to_owned(), Value::from(input.now.as_str())),
    ])
}

/// A failed verdict closes the attempt and spends one bounded repair (or fails the task).
fn fail_attempt(
    state: &CompanyState,
    input: &ReviewerVerdict,
    task: &Task,
    mut closed: Attempt,
) -> EngineResult {
    closed.status = AttemptStatus::Failed;
    closed.ended_at = Some(input.now.clone());
    let mut updated = task.clone();
    updated.status = next_attempt_outcome(task.attempt_ids.len()).status;
    single(
        state,
        &input.new_event.id,
        &input.now,
        vec![
            put_attempt(&closed.id.clone(), closed),
            put_task(&task.id, updated),
        ],
    )
}

/// `recordQaVerdict`: a pass leaves the attempt running and the task `verifying` (QA proves
/// the work, it does not close it); a fail closes the attempt and spends a repair.
///
/// # Errors
/// The live-attempt codes, `task_not_verifying`, `qa_evidence_unknown`,
/// `qa_criterion_unknown`, `qa_verdict_already_recorded`, or `qa_evidence_incomplete`.
pub fn record_qa_verdict(
    state: &CompanyState,
    input: &ReviewerVerdict,
) -> Result<EngineResult, CompanyError> {
    let (task, attempt) = assert_live_attempt(state, &input.task_id, &input.attempt_id)?;
    assert_reviewer_references(state, input, &QA_CODES, task, attempt)?;
    if attempt.qa_verdict.is_some() {
        return Err(CompanyError::new(
            "qa_verdict_already_recorded",
            format!("Attempt {} already carries a QA verdict.", attempt.id),
        ));
    }
    let mut next = attempt.clone();
    next.qa_verdict = Some(verdict_record(input));
    if input.verdict == ReviewVerdictKind::Fail {
        return Ok(fail_attempt(state, input, task, next));
    }
    assert_passing_evidence(state, task, attempt, input, "qa_evidence_incomplete")?;
    Ok(single(
        state,
        &input.new_event.id,
        &input.now,
        vec![put_attempt(&attempt.id, next)],
    ))
}

/// `recordJudgeVerdict`: the only transition that marks a task `done`, after a QA pass and
/// against the same evidence.
///
/// # Errors
/// The live-attempt codes, `task_not_verifying`, `judge_evidence_unknown`,
/// `judge_criterion_unknown`, `judge_requires_qa_pass`, `judge_verdict_already_recorded`, or
/// `judge_evidence_incomplete`.
pub fn record_judge_verdict(
    state: &CompanyState,
    input: &ReviewerVerdict,
) -> Result<EngineResult, CompanyError> {
    let (task, attempt) = assert_live_attempt(state, &input.task_id, &input.attempt_id)?;
    assert_reviewer_references(state, input, &JUDGE_CODES, task, attempt)?;
    let qa_passed = attempt
        .qa_verdict
        .as_ref()
        .is_some_and(|record| record.get("verdict").and_then(Value::as_str) == Some("pass"));
    if !qa_passed {
        return Err(CompanyError::new(
            "judge_requires_qa_pass",
            format!(
                "Task {} has no passing QA verdict on attempt {}.",
                task.code, attempt.id
            ),
        ));
    }
    if attempt.judge_verdict.is_some() {
        return Err(CompanyError::new(
            "judge_verdict_already_recorded",
            format!("Attempt {} already carries a Judge verdict.", attempt.id),
        ));
    }
    let mut next = attempt.clone();
    next.judge_verdict = Some(verdict_record(input));
    if input.verdict == ReviewVerdictKind::Fail {
        return Ok(fail_attempt(state, input, task, next));
    }
    assert_passing_evidence(state, task, attempt, input, "judge_evidence_incomplete")?;
    next.status = AttemptStatus::Passed;
    next.ended_at = Some(input.now.clone());
    let mut done = task.clone();
    done.status = TaskStatus::Done;
    Ok(single(
        state,
        &input.new_event.id,
        &input.now,
        vec![put_attempt(&attempt.id, next), put_task(&task.id, done)],
    ))
}
