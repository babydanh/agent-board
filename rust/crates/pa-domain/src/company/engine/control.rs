//! Answering a pending question and the lifecycle actions on a managed session.

use pa_protocol::messages::{
    CompanySessionStatus, QuestionAnswerInput, QuestionAnswerInputDecision, QuestionStatus,
};
use serde_json::{Map, Value};

use super::{EngineEvent, EngineResult, put_question, put_session, single, wire_name};
use crate::company::state::{CompanyError, CompanyState};

/// A lifecycle action on a session (`TransitionAction`: the session actions minus `delete` and
/// `interrupt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionAction {
    /// Cooperative pause.
    Pause,
    /// Re-arm the process.
    Resume,
    /// Stop the process; bumps the run epoch.
    Kill,
    /// Stop and start again; bumps the run epoch.
    Restart,
    /// Free the pool slot, keep the record.
    Archive,
}

impl TransitionAction {
    /// Pause is cooperative: the session is `pausing` until the runtime confirms nothing runs.
    fn status(self) -> CompanySessionStatus {
        match self {
            Self::Pause => CompanySessionStatus::Pausing,
            Self::Resume => CompanySessionStatus::Starting,
            Self::Kill | Self::Restart => CompanySessionStatus::Stopping,
            Self::Archive => CompanySessionStatus::Archived,
        }
    }
}

/// `answerQuestion`: one answer wins, the run epoch must match, and an approval's action digest
/// must match the action still waiting.
///
/// # Errors
/// `question_not_found`, `question_not_pending`, `stale_run_epoch` or `approval_stale`.
pub fn answer_question(
    state: &CompanyState,
    input: &QuestionAnswerInput,
    now: &str,
    new_event: &EngineEvent,
) -> Result<EngineResult, CompanyError> {
    let question = state.questions.get(&input.question_id).ok_or_else(|| {
        CompanyError::new(
            "question_not_found",
            format!("Unknown question: {}", input.question_id),
        )
    })?;
    if question.status != QuestionStatus::Pending {
        return Err(CompanyError::new(
            "question_not_pending",
            format!(
                "Question {} is already {}.",
                question.id,
                wire_name(&question.status)
            ),
        ));
    }
    if input.run_epoch != question.run_epoch {
        return Err(CompanyError::new(
            "stale_run_epoch",
            format!(
                "Question {} belongs to epoch {}, not {}.",
                question.id, question.run_epoch, input.run_epoch
            ),
        ));
    }
    if let (Some(given), Some(waiting)) = (&input.action_digest, &question.action_digest)
        && given != waiting
    {
        return Err(CompanyError::new(
            "approval_stale",
            "Phiếu duyệt này trỏ tới một hành động khác với hành động đang chờ.",
        ));
    }
    let mut answer = Map::new();
    // A map of plain answer structs always serializes; Null would only mark a serde bug.
    answer.insert(
        "answers".to_owned(),
        serde_json::to_value(&input.answers).unwrap_or_default(),
    );
    if let Some(decision) = &input.decision {
        answer.insert("decision".to_owned(), Value::from(wire_name(decision)));
    }
    answer.insert(
        "requestId".to_owned(),
        Value::from(input.request_id.as_str()),
    );
    let mut answered = question.clone();
    answered.status = if input.decision == Some(QuestionAnswerInputDecision::Reject) {
        QuestionStatus::Rejected
    } else {
        QuestionStatus::Answered
    };
    answered.answer = Some(answer);
    answered.resolved_at = Some(now.to_owned());
    Ok(single(
        state,
        &new_event.id,
        now,
        vec![put_question(&question.id, answered)],
    ))
}

/// `controlSession`: restart and kill bump the run epoch, so everything queued against the old
/// process becomes invalid by construction; archive keeps the record.
///
/// # Errors
/// `session_not_found` or `stale_run_epoch`.
pub fn control_session(
    state: &CompanyState,
    session_id: &str,
    action: TransitionAction,
    run_epoch: i64,
    now: &str,
    new_event: &EngineEvent,
) -> Result<EngineResult, CompanyError> {
    let session = state.sessions.get(session_id).ok_or_else(|| {
        CompanyError::new(
            "session_not_found",
            format!("Unknown session: {session_id}"),
        )
    })?;
    if session.run_epoch != run_epoch {
        return Err(CompanyError::new(
            "stale_run_epoch",
            format!(
                "Session {} is at epoch {}, not {run_epoch}.",
                session.code, session.run_epoch
            ),
        ));
    }
    let mut next = session.clone();
    if matches!(action, TransitionAction::Restart | TransitionAction::Kill) {
        next.run_epoch += 1;
    }
    next.status = action.status();
    Ok(single(
        state,
        &new_event.id,
        now,
        vec![put_session(session_id, next)],
    ))
}
