//! Ports of `companyEngine.test.ts`, `companyPromptIntake.test.ts`, `companyQuestions.test.ts`,
//! the verification-gate and repair-bound cases of `companyWorkflow.test.ts`, and the engine half
//! of `companyTaskDelivery.test.ts`.

use std::collections::BTreeMap;

use pa_protocol::messages::{
    AcceptanceCriterion, AcceptanceCriterionKind, Attempt, AttemptStatus, CompanyRole,
    CompanySession, CompanySessionStatus, Contract, ContractStatus, PromptAttachment, Question,
    QuestionAnswer, QuestionAnswerInput, QuestionAnswerInputDecision, Requirement, RequirementKind,
    RequirementStatus, SubmitPromptInput, SubmitPromptInputDelivery, Task, TaskExecutionMode,
    TaskStatus, VerificationCommand, VerificationEvidence, VerificationProfile, WorkspaceChange,
    WorkspaceChangeKind,
};

use super::intake::graphemes;
use super::*;
use crate::company::state::{
    CompanyError, CompanyState, apply_company_event, create_initial_company_state,
};

const NOW: &str = "2026-01-01T00:00:00.000Z";
const CRITERION_ID: &str = "c1";
const CONTRACT_ID: &str = "a4f0a2f6-6a2f-4f2f-9a4f-1f2a3b4c5d6e";
const TASK_ID: &str = "task-1";
const ATTEMPT_ID: &str = "attempt-1";
const SESSION_ID: &str = "33333333-3333-4333-8333-333333333333";
const COMMAND_ID: &str = "cmd-1";

/// Sequential ids standing in for Node's `randomUUID()`.
#[derive(Default)]
struct SeqIds(usize);

impl IdSource for SeqIds {
    fn next_id(&mut self) -> String {
        self.0 += 1;
        format!("00000000-0000-4000-8000-{:012}", self.0)
    }
}

fn fresh_state() -> CompanyState {
    create_initial_company_state("C:/workspace", None)
}

fn apply_all(state: &CompanyState, events: &[crate::company::state::CompanyEvent]) -> CompanyState {
    events.iter().fold(state.clone(), |current, event| {
        apply_company_event(&current, event).unwrap()
    })
}

fn new_event(id: &str) -> EngineEvent {
    EngineEvent { id: id.to_owned() }
}

fn grapheme_count(text: &str) -> usize {
    graphemes(text).count()
}

fn submission(text: &str) -> PromptSubmission {
    PromptSubmission {
        prompt: SubmitPromptInput {
            request_id: "request-1".to_owned(),
            text: text.to_owned(),
            target_contract_id: None,
            target_session_id: None,
            delivery: SubmitPromptInputDelivery::Prompt,
            mode: None,
            attachments: None,
        },
        raw_text_artifact_id: "a808ab7e-1ad4-45b6-994b-e9c209289934".to_owned(),
        now: NOW.to_owned(),
    }
}

fn utf16_slice(text: &str, start: i64, end: i64) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let range = usize::try_from(start).unwrap()..usize::try_from(end).unwrap();
    String::from_utf16(&units[range]).unwrap()
}

fn criterion(id: &str, required: bool) -> AcceptanceCriterion {
    AcceptanceCriterion {
        id: id.to_owned(),
        requirement_ids: vec!["r1".to_owned()],
        description: "tests pass".to_owned(),
        kind: AcceptanceCriterionKind::Command,
        required,
    }
}

fn contract(status: ContractStatus) -> Contract {
    Contract {
        id: CONTRACT_ID.to_owned(),
        code: "PA-C0001".to_owned(),
        revision: 1,
        title: None,
        summary: None,
        prompt_ids: Vec::new(),
        requirements: Vec::new(),
        phases: Vec::new(),
        tasks: Vec::new(),
        assumptions: Vec::new(),
        decisions: Vec::new(),
        risks: None,
        acceptance: vec![criterion(CRITERION_ID, true)],
        architecture_reviews: None,
        related_files: None,
        status,
    }
}

fn task(status: TaskStatus, attempt_ids: &[&str]) -> Task {
    Task {
        id: TASK_ID.to_owned(),
        code: "PA-T0001".to_owned(),
        contract_id: CONTRACT_ID.to_owned(),
        phase_id: "phase-1".to_owned(),
        title: "List files".to_owned(),
        requirement_ids: Vec::new(),
        depends_on: Vec::new(),
        workstream_id: "w1".to_owned(),
        read_scopes: Vec::new(),
        write_scopes: Vec::new(),
        shared_resources: Vec::new(),
        acceptance: vec![CRITERION_ID.to_owned()],
        execution_mode: TaskExecutionMode::Session,
        session_id: None,
        status,
        attempt_ids: attempt_ids.iter().map(|id| (*id).to_owned()).collect(),
        route_reason: "only task".to_owned(),
        related_files: None,
    }
}

fn attempt(evidence_ids: &[&str]) -> Attempt {
    Attempt {
        id: ATTEMPT_ID.to_owned(),
        task_id: TASK_ID.to_owned(),
        session_id: SESSION_ID.to_owned(),
        run_epoch: 0,
        started_at: NOW.to_owned(),
        ended_at: None,
        status: AttemptStatus::Running,
        changes: Vec::new(),
        evidence_ids: evidence_ids.iter().map(|id| (*id).to_owned()).collect(),
        qa_verdict: None,
        judge_verdict: None,
        error: None,
    }
}

fn evidence(id: &str, command_id: &str, exit_code: Option<i64>) -> VerificationEvidence {
    VerificationEvidence {
        id: id.to_owned(),
        command: VerificationCommand {
            id: command_id.to_owned(),
            executable: "npm".to_owned(),
            argv: vec!["test".to_owned()],
            cwd: "C:/w".to_owned(),
            timeout_seconds: 600,
        },
        started_at: NOW.to_owned(),
        ended_at: "2026-01-01T00:00:09.000Z".to_owned(),
        exit_code,
        signal: None,
        stdout_artifact_id: None,
        stderr_artifact_id: None,
        prerequisites: None,
        criterion_ids: vec![CRITERION_ID.to_owned()],
    }
}

/// A task in `status` on the approved contract, with one live attempt.
fn delivery_state(status: TaskStatus, attempt_ids: &[&str]) -> CompanyState {
    let mut state = fresh_state();
    state
        .contracts
        .insert(CONTRACT_ID.to_owned(), contract(ContractStatus::Approved));
    state
        .tasks
        .insert(TASK_ID.to_owned(), task(status, attempt_ids));
    state.attempts.insert(ATTEMPT_ID.to_owned(), attempt(&[]));
    state.settings.verification_profiles.insert(
        CRITERION_ID.to_owned(),
        VerificationProfile {
            id: "unit".to_owned(),
            criterion_ids: vec![CRITERION_ID.to_owned()],
            commands: vec![evidence("_", COMMAND_ID, None).command],
            prerequisites: vec!["dependencies installed".to_owned()],
            output_scopes: Vec::new(),
        },
    );
    state
}

/// Records evidence against the live attempt, as the coordinator's verify step does.
fn with_evidence(mut state: CompanyState, id: &str, exit_code: Option<i64>) -> CompanyState {
    state
        .evidence
        .insert(id.to_owned(), evidence(id, COMMAND_ID, exit_code));
    state
        .attempts
        .get_mut(ATTEMPT_ID)
        .unwrap()
        .evidence_ids
        .push(id.to_owned());
    state
}

fn verdict(kind: ReviewVerdictKind, evidence_ids: &[&str]) -> ReviewerVerdict {
    ReviewerVerdict {
        task_id: TASK_ID.to_owned(),
        attempt_id: ATTEMPT_ID.to_owned(),
        session_id: "qa-1".to_owned(),
        run_epoch: 2,
        verdict: kind,
        evidence_ids: evidence_ids.iter().map(|id| (*id).to_owned()).collect(),
        criterion_ids: vec![CRITERION_ID.to_owned()],
        notes: Vec::new(),
        now: "2026-01-01T00:01:00.000Z".to_owned(),
        new_event: new_event("event-verdict"),
    }
}

#[track_caller]
fn assert_code<T: std::fmt::Debug>(result: Result<T, CompanyError>, code: &str) {
    assert_eq!(result.unwrap_err().code, code);
}

// ── companyEngine.test.ts ────────────────────────────────────────────────

#[test]
fn stores_a_prompt_once_keeping_only_a_bounded_preview_in_the_snapshot() {
    let state = fresh_state();
    let body = format!("start-of-prompt {} end-of-prompt", "filler ".repeat(200));
    let result = create_prompt_submission(&state, &submission(&body), &mut SeqIds::default());
    let next = apply_all(&state, &result.events);

    assert_eq!(next.revision, 1);
    assert_eq!(next.prompts.len(), 1);
    let stored = next.prompts.values().next().unwrap();
    assert!(grapheme_count(&stored.preview) <= 240);
    assert!(stored.preview.contains("start-of-prompt"));
    assert!(
        !serde_json::to_string(&next.prompts)
            .unwrap()
            .contains("end-of-prompt")
    );
}

#[test]
fn truncates_a_long_preview_on_a_grapheme_boundary_never_mid_sequence() {
    let state = fresh_state();
    let emoji = "\u{1F469}\u{200D}\u{1F4BB}".repeat(300);
    let result = create_prompt_submission(&state, &submission(&emoji), &mut SeqIds::default());
    let stored = apply_all(&state, &result.events)
        .prompts
        .into_values()
        .next()
        .unwrap();

    assert_eq!(grapheme_count(&stored.preview), 240);
    assert_eq!(stored.preview, "\u{1F469}\u{200D}\u{1F4BB}".repeat(240));
}

#[test]
fn counts_combining_marks_flags_and_skin_tones_as_one_grapheme() {
    // NFD Vietnamese (e + U+0302 + U+0301), a flag pair, a toned emoji, CR LF.
    assert_eq!(build_preview("e\u{302}\u{301}x", 1), "e\u{302}\u{301}");
    assert_eq!(
        build_preview("\u{1F1FB}\u{1F1F3}\u{1F1FA}\u{1F1F8}", 1),
        "\u{1F1FB}\u{1F1F3}"
    );
    assert_eq!(
        build_preview("\u{1F44D}\u{1F3FD}!", 1),
        "\u{1F44D}\u{1F3FD}"
    );
    assert_eq!(build_preview("\r\nx", 1), "\r\n");
    assert_eq!(build_preview("abc", 240), "abc");
}

#[test]
fn issues_a_fresh_id_per_prompt_and_never_reuses_one() {
    let state = fresh_state();
    let mut ids = SeqIds::default();
    let first = apply_all(
        &state,
        &create_prompt_submission(&state, &submission("add a file browser"), &mut ids).events,
    );
    let second = apply_all(
        &first,
        &create_prompt_submission(&first, &submission("add a file browser"), &mut ids).events,
    );
    assert_eq!(second.prompts.len(), 2);
}

fn approvable() -> CompanyState {
    let mut state = fresh_state();
    let mut sound = contract(ContractStatus::AwaitingApproval);
    sound.requirements = vec![Requirement {
        id: "r1".to_owned(),
        prompt_id: "p1".to_owned(),
        fragment_ids: Vec::new(),
        text: "list workspace files".to_owned(),
        kind: RequirementKind::Goal,
        status: RequirementStatus::Planned,
    }];
    let mut only = task(TaskStatus::Planned, &[]);
    only.requirement_ids = vec!["r1".to_owned()];
    sound.tasks = vec![only];
    state.contracts.insert(CONTRACT_ID.to_owned(), sound);
    state
}

#[test]
fn refuses_to_approve_a_contract_whose_plan_has_a_hole() {
    let mut state = approvable();
    let hole = state.contracts.get_mut(CONTRACT_ID).unwrap();
    hole.tasks.clear();
    hole.acceptance.clear();
    let error = approve_contract(&state, CONTRACT_ID, 1, NOW, &mut SeqIds::default()).unwrap_err();
    assert_eq!(error.code, "contract_invalid");
    assert!(error.message.starts_with("Hợp đồng PA-C0001 còn thiếu: "));
}

#[test]
fn approves_a_sound_contract_and_records_the_approval_immutably() {
    let state = approvable();
    let result = approve_contract(&state, CONTRACT_ID, 1, NOW, &mut SeqIds::default()).unwrap();
    assert_eq!(result.events[0].at, NOW);
    let next = apply_all(&state, &result.events);
    assert_eq!(next.contracts[CONTRACT_ID].status, ContractStatus::Approved);
    assert_eq!(
        state.contracts[CONTRACT_ID].status,
        ContractStatus::AwaitingApproval
    );
}

#[test]
fn rejects_an_approval_aimed_at_a_stale_revision_an_unknown_contract_or_a_wrong_status() {
    let mut state = approvable();
    state.contracts.get_mut(CONTRACT_ID).unwrap().revision = 3;
    let mut ids = SeqIds::default();
    assert_code(
        approve_contract(&state, CONTRACT_ID, 2, NOW, &mut ids),
        "company_revision_conflict",
    );
    assert_code(
        approve_contract(&state, "nope", 3, NOW, &mut ids),
        "contract_not_found",
    );
    state.contracts.get_mut(CONTRACT_ID).unwrap().status = ContractStatus::Draft;
    assert_code(
        approve_contract(&state, CONTRACT_ID, 3, NOW, &mut ids),
        "contract_not_awaiting_approval",
    );
}

#[test]
fn marks_a_task_running_with_a_fresh_attempt_and_never_overwrites_history() {
    let mut state = fresh_state();
    state.tasks.insert(
        TASK_ID.to_owned(),
        task(TaskStatus::Ready, &["existing-attempt"]),
    );
    let start = AttemptStart {
        task_id: TASK_ID.to_owned(),
        session_id: SESSION_ID.to_owned(),
        run_epoch: 0,
        attempt_id: "attempt-2".to_owned(),
        now: NOW.to_owned(),
        new_event: new_event("event-1"),
    };
    let next = apply_all(&state, &start_task_attempt(&state, &start).unwrap().events);

    assert_eq!(next.attempts.len(), 1);
    assert_eq!(next.attempts["attempt-2"].status, AttemptStatus::Running);
    assert_eq!(
        next.tasks[TASK_ID].attempt_ids,
        ["existing-attempt", "attempt-2"]
    );
    assert_eq!(next.tasks[TASK_ID].status, TaskStatus::Running);
}

#[test]
fn refuses_to_start_a_task_that_is_already_running_or_unknown() {
    let mut state = fresh_state();
    state
        .tasks
        .insert(TASK_ID.to_owned(), task(TaskStatus::Running, &[]));
    let mut start = AttemptStart {
        task_id: TASK_ID.to_owned(),
        session_id: SESSION_ID.to_owned(),
        run_epoch: 0,
        attempt_id: "attempt-2".to_owned(),
        now: NOW.to_owned(),
        new_event: new_event("event-1"),
    };
    assert_code(start_task_attempt(&state, &start), "task_not_runnable");
    start.task_id = "nope".to_owned();
    assert_code(start_task_attempt(&state, &start), "task_not_found");
}

fn outcome(evidence: Vec<VerificationEvidence>) -> AttemptOutcome {
    AttemptOutcome {
        attempt_id: ATTEMPT_ID.to_owned(),
        criterion_commands: BTreeMap::from([(
            CRITERION_ID.to_owned(),
            vec![COMMAND_ID.to_owned()],
        )]),
        evidence,
        now: "2026-01-01T00:00:10.000Z".to_owned(),
        new_event: new_event("event-outcome"),
    }
}

#[test]
fn records_a_failing_verification_as_not_done_and_asks_for_one_repair() {
    let state = delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]);
    let failing = outcome(vec![evidence("e1", COMMAND_ID, Some(1))]);
    let next = apply_all(
        &state,
        &record_attempt_outcome(&state, &failing).unwrap().events,
    );

    assert_eq!(next.tasks[TASK_ID].status, TaskStatus::ChangesRequested);
    assert_eq!(next.attempts[ATTEMPT_ID].status, AttemptStatus::Failed);
}

#[test]
fn marks_a_task_done_only_when_every_required_criterion_has_passing_evidence() {
    let state = delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]);
    let passing = vec![evidence("e1", COMMAND_ID, Some(0))];
    let result = record_attempt_outcome(&state, &outcome(passing.clone())).unwrap();
    let next = apply_all(&state, &result.events);

    assert_eq!(next.tasks[TASK_ID].status, TaskStatus::Done);
    assert_eq!(next.evidence.into_values().collect::<Vec<_>>(), passing);
    assert_eq!(next.attempts[ATTEMPT_ID].evidence_ids, ["e1"]);
    assert_eq!(
        next.attempts[ATTEMPT_ID].ended_at.as_deref(),
        Some("2026-01-01T00:00:10.000Z")
    );
}

#[test]
fn refuses_an_outcome_for_a_task_with_no_acceptance_criteria() {
    let mut state = delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]);
    state.contracts.clear();
    assert_code(
        record_attempt_outcome(&state, &outcome(Vec::new())),
        "task_has_no_acceptance",
    );
    assert_code(
        record_attempt_outcome(&fresh_state(), &outcome(Vec::new())),
        "attempt_not_found",
    );
}

// ── companyPromptIntake.test.ts ──────────────────────────────────────────

#[test]
fn keeps_every_prompt_fragment_and_attachment_linked_to_its_stored_prompt() {
    let text = "Implement this \u{1F9D1}\u{1F3FD}\u{200D}\u{1F4BB}.\n\n1. inspect related files\n2. add a regression test\n\nDo not alter unrelated files.";
    let attachments = vec![PromptAttachment {
        artifact_id: "c49254d5-a11f-4e4f-9f49-71b62b770c6f".to_owned(),
        file_name: "screen.png".to_owned(),
        media_type: "image/png".to_owned(),
        byte_length: 12,
        sha256: "sha256".to_owned(),
    }];
    let mut input = submission(text);
    input.prompt.target_contract_id = Some("contract-1".to_owned());
    input.prompt.attachments = Some(attachments.clone());
    let result = create_prompt_submission(&fresh_state(), &input, &mut SeqIds::default());
    let prompt = apply_all(&fresh_state(), &result.events)
        .prompts
        .into_values()
        .next()
        .unwrap();

    assert_eq!(prompt.target_contract_id.as_deref(), Some("contract-1"));
    assert_eq!(prompt.attachments, Some(attachments));
    let pieces: Vec<String> = prompt
        .fragments
        .iter()
        .map(|f| utf16_slice(text, f.start, f.end))
        .collect();
    assert_eq!(
        pieces,
        [
            "Implement this \u{1F9D1}\u{1F3FD}\u{200D}\u{1F4BB}.\n\n",
            "1. inspect related files\n",
            "2. add a regression test\n\n",
            "Do not alter unrelated files.",
        ]
    );
    let ordinals: Vec<i64> = prompt.fragments.iter().map(|f| f.ordinal).collect();
    assert_eq!(ordinals, [0, 1, 2, 3]);
}

#[test]
fn never_splits_a_fenced_block_and_keeps_an_empty_prompt_fragment_free() {
    // As in Node, a fence opening line is never a boundary itself, even after a blank line.
    let text =
        "Intro\n\n\u{60}\u{60}\u{60}\n- not an item\n\nstill code\n\u{60}\u{60}\u{60}\n- item";
    let fragments = fragment_prompt(text, &mut SeqIds::default());
    let pieces: Vec<String> = fragments
        .iter()
        .map(|f| utf16_slice(text, f.start, f.end))
        .collect();
    assert_eq!(
        pieces,
        [
            "Intro\n\n\u{60}\u{60}\u{60}\n- not an item\n\nstill code\n\u{60}\u{60}\u{60}\n",
            "- item",
        ]
    );
    assert_eq!(fragment_prompt("", &mut SeqIds::default()), Vec::new());
}

// ── companyQuestions.test.ts ─────────────────────────────────────────────

fn question() -> Question {
    serde_json::from_value(serde_json::json!({
        "id": "question-1",
        "sessionId": SESSION_ID,
        "runEpoch": 2,
        "kind": "approval",
        "title": "Approve writing src/app.ts?",
        "questions": [{
            "id": "q1",
            "question": "Approve?",
            // Node's fixture carries option ids and a string `recommended`, which the schema
            // does not; the wire shape is used here.
            "options": [
                {"label": "Approve once", "description": "write the file"},
                {"label": "Reject"}
            ],
            "recommended": 0
        }],
        "actionDigest": "digest-abc",
        "status": "pending",
        "createdAt": NOW
    }))
    .unwrap()
}

fn answer_input(decision: Option<QuestionAnswerInputDecision>) -> QuestionAnswerInput {
    QuestionAnswerInput {
        request_id: "request-9".to_owned(),
        question_id: "question-1".to_owned(),
        run_epoch: 2,
        action_digest: None,
        answers: BTreeMap::from([(
            "q1".to_owned(),
            QuestionAnswer {
                selected_indices: vec![0],
                text: None,
                is_other: false,
            },
        )]),
        decision,
    }
}

fn state_with_question() -> CompanyState {
    let mut state = fresh_state();
    state.questions.insert("question-1".to_owned(), question());
    state
}

#[test]
fn uses_the_caller_timestamp_for_the_answer_and_journal_event() {
    let state = state_with_question();
    let now = "2030-07-08T09:10:11.000Z";
    let input = answer_input(Some(QuestionAnswerInputDecision::ApproveOnce));
    let events = answer_question(&state, &input, now, &new_event("e"))
        .unwrap()
        .events;
    let stored = apply_all(&state, &events)
        .questions
        .remove("question-1")
        .unwrap();

    assert_eq!(stored.resolved_at.as_deref(), Some(now));
    assert_eq!(events[0].at, now);
    assert_eq!(
        stored.status,
        pa_protocol::messages::QuestionStatus::Answered
    );
    let answer = stored.answer.unwrap();
    assert_eq!(answer["decision"], "approve_once");
    assert_eq!(answer["requestId"], "request-9");
    assert_eq!(
        answer["answers"]["q1"]["selectedIndices"],
        serde_json::json!([0])
    );
}

#[test]
fn refuses_a_second_answer_to_the_same_question() {
    let state = state_with_question();
    let input = answer_input(Some(QuestionAnswerInputDecision::ApproveOnce));
    let answered = apply_all(
        &state,
        &answer_question(&state, &input, NOW, &new_event("e1"))
            .unwrap()
            .events,
    );
    assert_code(
        answer_question(&answered, &input, NOW, &new_event("e2")),
        "question_not_pending",
    );
}

#[test]
fn refuses_an_answer_aimed_at_a_stale_run_epoch() {
    let mut input = answer_input(Some(QuestionAnswerInputDecision::ApproveOnce));
    input.run_epoch = 1;
    assert_code(
        answer_question(&state_with_question(), &input, NOW, &new_event("e")),
        "stale_run_epoch",
    );
}

#[test]
fn refuses_an_approval_whose_payload_digest_no_longer_matches() {
    let mut input = answer_input(Some(QuestionAnswerInputDecision::ApproveOnce));
    input.action_digest = Some("a-different-action".to_owned());
    assert_code(
        answer_question(&state_with_question(), &input, NOW, &new_event("e")),
        "approval_stale",
    );
    input.question_id = "nope".to_owned();
    assert_code(
        answer_question(&state_with_question(), &input, NOW, &new_event("e")),
        "question_not_found",
    );
}

#[test]
fn marks_a_rejected_approval_as_rejected_not_answered() {
    let state = state_with_question();
    let input = answer_input(Some(QuestionAnswerInputDecision::Reject));
    let next = apply_all(
        &state,
        &answer_question(&state, &input, NOW, &new_event("e"))
            .unwrap()
            .events,
    );
    assert_eq!(
        next.questions["question-1"].status,
        pa_protocol::messages::QuestionStatus::Rejected
    );
}

fn session_state(status: CompanySessionStatus, run_epoch: i64) -> CompanyState {
    let mut state = fresh_state();
    state.sessions.insert(
        SESSION_ID.to_owned(),
        CompanySession {
            id: SESSION_ID.to_owned(),
            code: "PA-S0001".to_owned(),
            name: "worker-1".to_owned(),
            role: CompanyRole::Worker,
            workstream_id: "w1".to_owned(),
            workspace_key: "c:/w".to_owned(),
            cwd: None,
            requested_model: "p/m".to_owned(),
            effective_model: None,
            native_session_id: None,
            native_session_path: None,
            agent_id: None,
            run_epoch,
            status,
            active_task_id: None,
            last_used_at: NOW.to_owned(),
            context_snapshot: None,
            handoff_artifact_id: None,
            insight: None,
        },
    );
    state
}

fn control(state: &CompanyState, action: TransitionAction, epoch: i64) -> CompanyState {
    let result = control_session(state, SESSION_ID, action, epoch, NOW, &new_event("e")).unwrap();
    apply_all(state, &result.events)
}

#[test]
fn bumps_the_epoch_on_restart_so_old_answers_cannot_land() {
    let next = control(
        &session_state(CompanySessionStatus::Busy, 2),
        TransitionAction::Restart,
        2,
    );
    assert_eq!(next.sessions[SESSION_ID].run_epoch, 3);
    assert_eq!(
        next.sessions[SESSION_ID].status,
        CompanySessionStatus::Stopping
    );
    let killed = control(
        &session_state(CompanySessionStatus::Busy, 2),
        TransitionAction::Kill,
        2,
    );
    assert_eq!(killed.sessions[SESSION_ID].run_epoch, 3);
}

#[test]
fn refuses_a_control_aimed_at_a_stale_epoch_or_an_unknown_session() {
    let state = session_state(CompanySessionStatus::Busy, 5);
    assert_code(
        control_session(
            &state,
            SESSION_ID,
            TransitionAction::Pause,
            4,
            NOW,
            &new_event("e"),
        ),
        "stale_run_epoch",
    );
    assert_code(
        control_session(
            &state,
            "nope",
            TransitionAction::Pause,
            5,
            NOW,
            &new_event("e"),
        ),
        "session_not_found",
    );
}

#[test]
fn pauses_and_resumes_an_idle_session_without_changing_its_epoch() {
    let paused = control(
        &session_state(CompanySessionStatus::Idle, 2),
        TransitionAction::Pause,
        2,
    );
    assert_eq!(
        paused.sessions[SESSION_ID].status,
        CompanySessionStatus::Pausing
    );
    assert_eq!(paused.sessions[SESSION_ID].run_epoch, 2);
    let resumed = control(&paused, TransitionAction::Resume, 2);
    assert_eq!(
        resumed.sessions[SESSION_ID].status,
        CompanySessionStatus::Starting
    );
    assert_eq!(resumed.sessions[SESSION_ID].run_epoch, 2);
}

#[test]
fn archives_a_session_and_keeps_its_record() {
    let next = control(
        &session_state(CompanySessionStatus::Idle, 2),
        TransitionAction::Archive,
        2,
    );
    assert_eq!(next.sessions.len(), 1);
    assert_eq!(
        next.sessions[SESSION_ID].status,
        CompanySessionStatus::Archived
    );
}

// ── companyWorkflow.test.ts: verification gate, repair bound ─────────────

fn commands(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<String>> {
    pairs
        .iter()
        .map(|(c, cmd)| ((*c).to_owned(), vec![(*cmd).to_owned()]))
        .collect()
}

#[test]
fn refuses_to_pass_a_required_criterion_whose_command_exited_non_zero() {
    let required = criterion("c1", true);
    let failing = evidence("e1", "cmd-1", Some(1));
    let verdict = evaluate_verification(&[&required], &commands(&[("c1", "cmd-1")]), &[&failing]);
    assert!(!verdict.passed);
    assert_eq!(
        (verdict.criteria[0].id.as_str(), verdict.criteria[0].passed),
        ("c1", false)
    );
}

#[test]
fn treats_a_missing_exit_code_as_blocked_rather_than_passed() {
    let required = criterion("c1", true);
    let timed_out = evidence("e1", "cmd-1", None);
    let verdict = evaluate_verification(&[&required], &commands(&[("c1", "cmd-1")]), &[&timed_out]);
    assert!(!verdict.passed);
    assert!(verdict.issues[0].contains("no exit code"));
}

#[test]
fn reports_a_criterion_with_no_recorded_evidence_at_all() {
    let required = criterion("c1", true);
    let verdict = evaluate_verification(&[&required], &commands(&[("c1", "cmd-1")]), &[]);
    assert!(!verdict.passed);
    assert!(verdict.issues[0].contains("No verification evidence"));
}

#[test]
fn passes_only_when_every_required_criterion_has_successful_evidence() {
    let (lint, build, optional) = (
        criterion("c1", true),
        criterion("c2", true),
        criterion("c3", false),
    );
    let map = commands(&[("c1", "cmd-1"), ("c2", "cmd-2"), ("c3", "cmd-3")]);
    let runs = [
        evidence("e1", "cmd-1", Some(0)),
        evidence("e2", "cmd-2", Some(0)),
        // The optional criterion failed; it must not block the verdict.
        evidence("e3", "cmd-3", Some(1)),
    ];
    let verdict = evaluate_verification(
        &[&lint, &build, &optional],
        &map,
        &runs.iter().collect::<Vec<_>>(),
    );
    assert!(verdict.passed);
    assert!(
        !verdict
            .criteria
            .iter()
            .find(|c| c.id == "c3")
            .unwrap()
            .passed
    );
}

#[test]
fn never_passes_a_task_held_only_to_optional_criteria_even_with_no_evidence() {
    let note = criterion("c1", false);
    assert!(!evaluate_verification(&[&note], &BTreeMap::new(), &[]).passed);
}

#[test]
fn asks_for_changes_twice_before_giving_up_then_stops_asking() {
    let decide = |n| {
        let next = next_attempt_outcome(n);
        (next.status, next.repair_cycles)
    };
    assert_eq!(decide(1), (TaskStatus::ChangesRequested, 1));
    assert_eq!(decide(2), (TaskStatus::ChangesRequested, 2));
    assert_eq!(decide(3), (TaskStatus::Failed, MAX_AUTOMATIC_REPAIR_CYCLES));
}

// ── companyTaskDelivery.test.ts (engine half) ────────────────────────────

fn worker_result(changes: Vec<WorkspaceChange>) -> WorkerTaskResult {
    WorkerTaskResult {
        task_id: TASK_ID.to_owned(),
        attempt_id: ATTEMPT_ID.to_owned(),
        session_id: SESSION_ID.to_owned(),
        run_epoch: 0,
        changes,
        now: NOW.to_owned(),
        new_event: new_event("event-result"),
    }
}

fn change() -> WorkspaceChange {
    WorkspaceChange {
        path: "src/delivery.ts".to_owned(),
        kind: WorkspaceChangeKind::Create,
        summary: "Add the delivery slice.".to_owned(),
        diff_artifact_id: None,
    }
}

#[test]
fn accepts_a_worker_result_once_and_moves_the_task_to_verifying() {
    let state = delivery_state(TaskStatus::Running, &[ATTEMPT_ID]);
    let result = record_task_result(&state, &worker_result(vec![change()])).unwrap();
    let next = apply_all(&state, &result.events);
    assert_eq!(next.tasks[TASK_ID].status, TaskStatus::Verifying);
    assert_eq!(next.attempts[ATTEMPT_ID].changes, [change()]);

    assert_code(
        record_task_result(&next, &worker_result(vec![change()])),
        "task_not_running",
    );
    let mut old_epoch = worker_result(vec![change()]);
    old_epoch.run_epoch = 7;
    assert_code(record_task_result(&state, &old_epoch), "stale_run_epoch");
    let mut reported = state.clone();
    reported.attempts.get_mut(ATTEMPT_ID).unwrap().changes = vec![change()];
    assert_code(
        record_task_result(&reported, &worker_result(vec![change()])),
        "task_result_already_recorded",
    );
}

#[test]
fn refuses_a_result_for_an_attempt_that_is_not_the_newest_live_one() {
    let state = delivery_state(TaskStatus::Running, &[ATTEMPT_ID, "attempt-2"]);
    assert_code(
        record_task_result(&state, &worker_result(Vec::new())),
        "stale_task_attempt",
    );
    let mut closed = delivery_state(TaskStatus::Running, &[ATTEMPT_ID]);
    closed.attempts.get_mut(ATTEMPT_ID).unwrap().status = AttemptStatus::Failed;
    assert_code(
        record_task_result(&closed, &worker_result(Vec::new())),
        "attempt_not_running",
    );
}

#[test]
fn refuses_a_qa_pass_that_is_not_backed_by_the_attempt_evidence() {
    let state = with_evidence(
        delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]),
        "e1",
        Some(0),
    );
    assert_code(
        record_qa_verdict(&state, &verdict(ReviewVerdictKind::Pass, &["unknown"])),
        "qa_evidence_unknown",
    );
    let mut stranger = verdict(ReviewVerdictKind::Pass, &["e1"]);
    stranger.criterion_ids = vec!["criterion-unknown".to_owned()];
    assert_code(record_qa_verdict(&state, &stranger), "qa_criterion_unknown");
    let unproven = delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]);
    assert_code(
        record_qa_verdict(&unproven, &verdict(ReviewVerdictKind::Pass, &[])),
        "qa_evidence_incomplete",
    );
    let failing = with_evidence(state.clone(), "e2", Some(1));
    assert_code(
        record_qa_verdict(&failing, &verdict(ReviewVerdictKind::Pass, &["e1", "e2"])),
        "qa_evidence_incomplete",
    );
}

#[test]
fn routes_a_failing_qa_verdict_to_a_bounded_repair_and_never_to_done() {
    let state = with_evidence(
        delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]),
        "e1",
        Some(1),
    );
    let result = record_qa_verdict(&state, &verdict(ReviewVerdictKind::Fail, &["e1"])).unwrap();
    let next = apply_all(&state, &result.events);
    assert_eq!(next.tasks[TASK_ID].status, TaskStatus::ChangesRequested);
    assert_eq!(next.attempts[ATTEMPT_ID].status, AttemptStatus::Failed);
    assert_eq!(
        next.attempts[ATTEMPT_ID].qa_verdict.as_ref().unwrap()["verdict"],
        "fail"
    );
}

#[test]
fn fails_the_task_outright_once_the_automatic_repair_budget_is_spent() {
    let state = delivery_state(
        TaskStatus::Verifying,
        &["attempt-a", "attempt-b", ATTEMPT_ID],
    );
    let result = record_qa_verdict(&state, &verdict(ReviewVerdictKind::Fail, &[])).unwrap();
    assert_eq!(
        apply_all(&state, &result.events).tasks[TASK_ID].status,
        TaskStatus::Failed
    );
}

#[test]
fn finalizes_the_attempt_and_the_task_only_on_a_passing_judge_verdict() {
    let state = with_evidence(
        delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]),
        "e1",
        Some(0),
    );
    let mut judge = verdict(ReviewVerdictKind::Pass, &["e1"]);
    judge.session_id = "judge-1".to_owned();
    judge.run_epoch = 3;
    assert_code(
        record_judge_verdict(&state, &judge),
        "judge_requires_qa_pass",
    );

    let qa = record_qa_verdict(&state, &verdict(ReviewVerdictKind::Pass, &["e1"])).unwrap();
    let passed = apply_all(&state, &qa.events);
    assert_eq!(passed.tasks[TASK_ID].status, TaskStatus::Verifying);
    assert_eq!(passed.attempts[ATTEMPT_ID].status, AttemptStatus::Running);
    assert_code(
        record_qa_verdict(&passed, &verdict(ReviewVerdictKind::Pass, &["e1"])),
        "qa_verdict_already_recorded",
    );

    let mut unknown = judge.clone();
    unknown.evidence_ids = vec!["unknown".to_owned()];
    assert_code(
        record_judge_verdict(&passed, &unknown),
        "judge_evidence_unknown",
    );

    let judged = apply_all(
        &passed,
        &record_judge_verdict(&passed, &judge).unwrap().events,
    );
    assert_eq!(judged.tasks[TASK_ID].status, TaskStatus::Done);
    let closed = &judged.attempts[ATTEMPT_ID];
    assert_eq!(closed.status, AttemptStatus::Passed);
    assert_eq!(closed.ended_at.as_deref(), Some(judge.now.as_str()));
    let qa_record = closed.qa_verdict.as_ref().unwrap();
    assert_eq!(
        (
            &qa_record["verdict"],
            &qa_record["sessionId"],
            &qa_record["runEpoch"]
        ),
        (
            &serde_json::json!("pass"),
            &serde_json::json!("qa-1"),
            &serde_json::json!(2)
        )
    );
    let judge_record = closed.judge_verdict.as_ref().unwrap();
    assert_eq!(
        (
            &judge_record["verdict"],
            &judge_record["sessionId"],
            &judge_record["runEpoch"]
        ),
        (
            &serde_json::json!("pass"),
            &serde_json::json!("judge-1"),
            &serde_json::json!(3)
        )
    );
    assert_code(record_judge_verdict(&judged, &judge), "attempt_not_running");
}

#[test]
fn offers_only_the_commands_of_profiles_that_claim_the_tasks_own_criteria() {
    let mut state = delivery_state(TaskStatus::Verifying, &[ATTEMPT_ID]);
    state.settings.verification_profiles.insert(
        "elsewhere".to_owned(),
        VerificationProfile {
            id: "other".to_owned(),
            criterion_ids: vec!["elsewhere".to_owned()],
            commands: vec![evidence("_", "cmd-other", None).command],
            prerequisites: Vec::new(),
            output_scopes: Vec::new(),
        },
    );
    let task = state.tasks[TASK_ID].clone();
    assert_eq!(
        approved_commands_by_criterion(&state, &task),
        commands(&[(CRITERION_ID, COMMAND_ID)])
    );
    let approved = approved_verification_command(&state, &task, COMMAND_ID).unwrap();
    assert_eq!(approved.profile_id, CRITERION_ID);
    assert_eq!(approved.criterion_ids, [CRITERION_ID]);
    assert_eq!(approved.prerequisites, ["dependencies installed"]);
    assert!(approved_verification_command(&state, &task, "cmd-other").is_none());
}

/// Splits Node's `Intl.Segmenter` gives (recorded with Node v24.14.0), as code points: GB11 needs
/// an extended pictographic before the ZWJ, Hangul jamo follow GB6-8, and Cf / Zl / Zp are
/// controls (GB4/5).
#[test]
fn grapheme_splits_match_intl_segmenter_for_zwj_hangul_and_format_controls() {
    let cases: &[(&[u32], &[&[u32]])] = &[
        (
            &[0x61, 0x200D, 0x2764, 0x78],
            &[&[0x61, 0x200D], &[0x2764], &[0x78]],
        ),
        (&[0x1F469, 0x200D, 0x2764], &[&[0x1F469, 0x200D, 0x2764]]),
        (
            &[0x1F469, 0x301, 0x200D, 0x2764],
            &[&[0x1F469, 0x301, 0x200D, 0x2764]],
        ),
        (&[0x2600, 0x200D, 0x2600], &[&[0x2600, 0x200D, 0x2600]]),
        (&[0x219A, 0x200D, 0x2764], &[&[0x219A, 0x200D], &[0x2764]]),
        (&[0x61, 0x1161], &[&[0x61], &[0x1161]]),
        (&[0x78, 0x11A8], &[&[0x78], &[0x11A8]]),
        (
            &[0x1100, 0x1161, 0x11A8, 0x78],
            &[&[0x1100, 0x1161, 0x11A8], &[0x78]],
        ),
        (&[0xAC00, 0x11A8, 0x78], &[&[0xAC00, 0x11A8], &[0x78]]),
        (&[0xAC01, 0x1161], &[&[0xAC01], &[0x1161]]),
        (&[0xAC00, 0x1161], &[&[0xAC00, 0x1161]]),
        (&[0x1100, 0xAC00], &[&[0x1100, 0xAC00]]),
        (&[0x200B, 0x301], &[&[0x200B], &[0x301]]),
        (&[0x2028, 0x301], &[&[0x2028], &[0x301]]),
        (&[0xFEFF, 0x301], &[&[0xFEFF], &[0x301]]),
        (&[0x61, 0xAD], &[&[0x61], &[0xAD]]),
        (&[0xAD, 0x61], &[&[0xAD], &[0x61]]),
        (&[0xE0001, 0x301], &[&[0xE0001], &[0x301]]),
    ];
    for &(input, expected) in cases {
        let text: String = input.iter().map(|&c| char::from_u32(c).unwrap()).collect();
        let got: Vec<Vec<u32>> = graphemes(&text)
            .map(|cluster| cluster.chars().map(u32::from).collect())
            .collect();
        let want: Vec<Vec<u32>> = expected.iter().map(|cluster| cluster.to_vec()).collect();
        assert_eq!(got, want, "{input:x?}");
    }
}
