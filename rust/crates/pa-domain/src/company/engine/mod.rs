//! The company engine, ported from `server/src/company/companyEngine.ts` with the pieces of
//! `companyWorkflow.ts` it calls (`evaluateVerification`, `nextAttemptOutcome`) and
//! `promptIntake.ts` (`fragmentPrompt`) (task 3.9, port-only, design §12b.2 P).
//!
//! Every lifecycle transition is a pure function from [`CompanyState`] to [`CompanyEvent`]s; the
//! caller commits them through the store, so the attempt, the task status and the evidence land in
//! one journal record or not at all. The rules: a Contract with a hole is never approved (the
//! graph rules of [`crate::company::contract::validate_contract`]); a running task is not started
//! again and attempts are only appended; "done" is earned from a command that exited 0, never from
//! a model's prose; repairs are bounded.
//!
//! Scope: per folder. The functions read one folder's `CompanyState` and return its next events;
//! nothing is kept between calls, nothing is per Node generation or per socket.
//!
//! Decisions (differences from Node):
//! - Node mints the ids of `createPromptSubmission` and `approveContract` with `randomUUID()`;
//!   here they come from the caller's [`IdSource`] (prompt id, fragment ids, event id, in Node's
//!   order), so the engine stays pure and the store keeps the only UUID source. The other
//!   transitions take their event id as Node does (`newEvent`).
//! - [`build_preview`] counts graphemes with a built-in approximation of Unicode's extended
//!   grapheme clusters (no segmentation crate in pa-domain): CR LF, combining marks of the common
//!   blocks (Latin, Vietnamese NFD, Cyrillic, Hebrew, Arabic, Thai), Hangul syllables (GB6-8), ZWJ
//!   emoji sequences after an extended pictographic (GB11), skin tones, variation selectors, tags
//!   and flag pairs stay whole, and Cc / Cf / Zl / Zp controls stand alone (GB4/5). Outside these
//!   tables it can differ from Node either way: a cluster it does not know (Indic spacing marks,
//!   prepend characters, conjuncts) counts as more than one, so the preview is shorter; a symbol
//!   its approximate pictographic ranges include but Unicode does not joins a preceding ZWJ, and
//!   a format character missing from its control list takes the marks after it, so the preview
//!   is longer. It never cuts inside a character.
//! - Criterion-to-command maps are `BTreeMap`s and verification profiles are visited in settings
//!   key order, where Node uses insertion order; [`approved_verification_command`] therefore
//!   returns the first matching profile by key when two profiles share a command id.
//! - The session actions are the closed enum [`TransitionAction`], so Node's
//!   `SESSION_STATUS_BY_ACTION` lookup cannot miss.
//! - Deferred: nothing of `companyEngine.ts` is left out; the coordinator glue that calls it
//!   (role checks, `task_not_active_for_session`, `company_role_forbidden`, running commands)
//!   belongs to `companyCoordinator.ts` and is not part of this module.
//!
//! Node cases ported:
//! - `companyEngine.test.ts`: "stores a prompt once, keeping only a bounded preview in the
//!   snapshot", "truncates a long preview on a grapheme boundary, never mid-surrogate", "issues a
//!   fresh display code per object and never reuses one", "refuses to approve a contract whose plan
//!   has a hole", "approves a sound contract and records the approval immutably", "rejects an
//!   approval aimed at a stale revision", "marks a task running with a fresh attempt and never
//!   overwrites history", "refuses to start a task that is already running", "records a failing
//!   verification as not done and asks for one repair", "marks a task done only when every
//!   required criterion has passing evidence".
//! - `companyPromptIntake.test.ts`: "keeps every prompt fragment and attachment linked to its
//!   stored prompt".
//! - `companyQuestions.test.ts`: "uses the caller timestamp for the answer and journal event",
//!   "refuses a second answer to the same question", "refuses an answer aimed at a stale run
//!   epoch", "refuses an approval whose payload digest no longer matches", "marks a rejected
//!   approval as rejected, not answered", "bumps the epoch on restart so old answers cannot land",
//!   "refuses a control aimed at a stale epoch", "pauses and resumes an idle session without
//!   changing its epoch", "archives a session and keeps its record", "refuses an unknown session".
//! - `companyWorkflow.test.ts`: "refuses to pass a required criterion whose command exited
//!   non-zero", "treats a missing exit code (timeout or kill) as blocked rather than passed",
//!   "reports a criterion with no recorded evidence at all", "passes only when every required
//!   criterion has successful evidence", "never passes a task held only to optional criteria, even
//!   with no evidence", "asks for changes twice before giving up, then stops asking".
//! - `companyTaskDelivery.test.ts`, the engine half of: "accepts a Worker result once, persists
//!   the changes and moves the task to verifying", "refuses a QA pass that is not backed by the
//!   attempt evidence", "routes a failing QA verdict to a bounded repair and never to done", "fails
//!   the task outright once the automatic repair budget is spent", "finalizes the attempt and the
//!   task only on a passing Judge verdict", "rejects out-of-order, stale-epoch and wrong-role
//!   verdicts" (the coordinator-only codes are not engine behaviour).

mod control;
mod delivery;
mod intake;
mod lifecycle;
#[cfg(test)]
mod tests;
mod verification;

use pa_protocol::messages::{
    Attempt, CompanyAttemptPutChange, CompanyAttemptPutChangeEntity, CompanyAttemptPutChangeOp,
    CompanyChange, CompanyContractPutChange, CompanyContractPutChangeEntity,
    CompanyContractPutChangeOp, CompanyEvidencePutChange, CompanyEvidencePutChangeEntity,
    CompanyEvidencePutChangeOp, CompanyPrompt, CompanyPromptPutChange,
    CompanyPromptPutChangeEntity, CompanyPromptPutChangeOp, CompanyQuestionPutChange,
    CompanyQuestionPutChangeEntity, CompanyQuestionPutChangeOp, CompanySession,
    CompanySessionPutChange, CompanySessionPutChangeEntity, CompanySessionPutChangeOp,
    CompanyTaskPutChange, CompanyTaskPutChangeEntity, CompanyTaskPutChangeOp, Contract, Question,
    Task, VerificationEvidence,
};
use serde::Serialize;

use crate::company::state::{CompanyEvent, CompanyState};

pub use control::{TransitionAction, answer_question, control_session};
pub use delivery::{
    ApprovedCommand, ReviewVerdictKind, ReviewerVerdict, WorkerTaskResult,
    approved_commands_by_criterion, approved_verification_command, evaluate_task_evidence,
    record_judge_verdict, record_qa_verdict, record_task_result, task_acceptance_criteria,
};
pub use intake::{PREVIEW_MAX_GRAPHEMES, build_preview, fragment_prompt};
pub use lifecycle::{
    AttemptOutcome, AttemptStart, PromptSubmission, approve_contract, create_prompt_submission,
    record_attempt_outcome, start_task_attempt,
};
pub use verification::{
    CriterionVerdict, MAX_AUTOMATIC_REPAIR_CYCLES, RepairDecision, VerificationVerdict,
    evaluate_verification, next_attempt_outcome,
};

/// Where the engine draws the ids Node mints with `randomUUID()`.
pub trait IdSource {
    /// A fresh, never reused id (a UUID in production).
    fn next_id(&mut self) -> String;
}

/// The journal record a transition is written as (`EngineEvent`); its sequence is derived from
/// the current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineEvent {
    /// Event id.
    pub id: String,
}

/// What a transition produces: events for the caller to commit.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineResult {
    /// The events, in commit order.
    pub events: Vec<CompanyEvent>,
}

/// One event at `state.revision + 1`, wrapped as the transition's result.
fn single(state: &CompanyState, id: &str, at: &str, changes: Vec<CompanyChange>) -> EngineResult {
    EngineResult {
        events: vec![CompanyEvent {
            id: id.to_owned(),
            sequence: state.revision + 1,
            at: at.to_owned(),
            base_revision: state.revision,
            changes,
        }],
    }
}

/// The wire spelling of an enum value, as Node interpolates it into a message.
fn wire_name<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::from("unknown"),
    }
}

macro_rules! put_change {
    ($name:ident, $value:ty, $variant:ident, $entity:ident :: $kind:ident, $op:ident) => {
        fn $name(id: &str, value: $value) -> CompanyChange {
            CompanyChange::$variant($variant {
                entity: $entity::$kind,
                op: $op::Put,
                id: id.to_owned(),
                value,
            })
        }
    };
}

put_change!(
    put_prompt,
    CompanyPrompt,
    CompanyPromptPutChange,
    CompanyPromptPutChangeEntity::Prompt,
    CompanyPromptPutChangeOp
);
put_change!(
    put_contract,
    Contract,
    CompanyContractPutChange,
    CompanyContractPutChangeEntity::Contract,
    CompanyContractPutChangeOp
);
put_change!(
    put_task,
    Task,
    CompanyTaskPutChange,
    CompanyTaskPutChangeEntity::Task,
    CompanyTaskPutChangeOp
);
put_change!(
    put_attempt,
    Attempt,
    CompanyAttemptPutChange,
    CompanyAttemptPutChangeEntity::Attempt,
    CompanyAttemptPutChangeOp
);
put_change!(
    put_evidence,
    VerificationEvidence,
    CompanyEvidencePutChange,
    CompanyEvidencePutChangeEntity::Evidence,
    CompanyEvidencePutChangeOp
);
put_change!(
    put_question,
    Question,
    CompanyQuestionPutChange,
    CompanyQuestionPutChangeEntity::Question,
    CompanyQuestionPutChangeOp
);
put_change!(
    put_session,
    CompanySession,
    CompanySessionPutChange,
    CompanySessionPutChangeEntity::Session,
    CompanySessionPutChangeOp
);
