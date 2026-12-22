//! Ports of `companyContractValidator.test.ts` and the `validateContract` /
//! `detectDependencyCycles` cases of `companyWorkflow.test.ts`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use pa_protocol::messages::{
    AcceptanceCriterion, AcceptanceCriterionKind, CompanyPrompt, Contract, ContractStatus, Phase,
    PromptFragment, ReadScope, ReadScopeKind, ReadScopeOperationsItem, Requirement,
    RequirementKind, RequirementStatus, Task, TaskExecutionMode, TaskStatus, VerificationCommand,
    VerificationProfile, WriteScope, WriteScopeKind, WriteScopeOperationsItem,
};

use super::*;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A fresh unique id, standing in for Node's `randomUUID()`.
fn fresh() -> String {
    format!("id-{:05}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn stored_prompt(fragment_count: i64) -> CompanyPrompt {
    CompanyPrompt {
        id: fresh(),
        raw_text_artifact_id: fresh(),
        preview: "add a standings board".to_owned(),
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
        fragments: (0..fragment_count)
            .map(|ordinal| PromptFragment {
                id: fresh(),
                start: ordinal * 12,
                end: ordinal * 12 + 11,
                ordinal,
            })
            .collect(),
        attachments: None,
        target_contract_id: None,
        target_session_id: None,
        routing_reason: None,
    }
}

struct Draft {
    contract: Contract,
    prompt: CompanyPrompt,
    /// Keyed by acceptance criterion id, as `CompanySettings` stores it.
    profiles: BTreeMap<String, VerificationProfile>,
    /// The criterion the draft's command profile is keyed by.
    command_criterion_id: String,
}

fn requirement(prompt_id: &str, fragment_id: &str, text: &str) -> Requirement {
    Requirement {
        id: fresh(),
        prompt_id: prompt_id.to_owned(),
        fragment_ids: vec![fragment_id.to_owned()],
        text: text.to_owned(),
        kind: RequirementKind::Goal,
        status: RequirementStatus::Planned,
    }
}

fn criterion(
    requirement_id: &str,
    description: &str,
    kind: AcceptanceCriterionKind,
    required: bool,
) -> AcceptanceCriterion {
    AcceptanceCriterion {
        id: fresh(),
        requirement_ids: vec![requirement_id.to_owned()],
        description: description.to_owned(),
        kind,
        required,
    }
}

fn phase(title: &str, ordinal: i64) -> Phase {
    Phase {
        id: fresh(),
        title: title.to_owned(),
        ordinal,
        task_ids: Vec::new(),
        acceptance_ids: Vec::new(),
    }
}

fn base_task(code: &str, contract_id: &str, phase_id: &str) -> Task {
    Task {
        id: fresh(),
        code: code.to_owned(),
        contract_id: contract_id.to_owned(),
        phase_id: phase_id.to_owned(),
        title: "build the standings view".to_owned(),
        requirement_ids: Vec::new(),
        depends_on: Vec::new(),
        workstream_id: "frontend".to_owned(),
        read_scopes: Vec::new(),
        write_scopes: Vec::new(),
        shared_resources: Vec::new(),
        acceptance: Vec::new(),
        execution_mode: TaskExecutionMode::Session,
        session_id: None,
        status: TaskStatus::Planned,
        attempt_ids: Vec::new(),
        route_reason: "independent slice".to_owned(),
        related_files: None,
    }
}

fn empty_contract() -> Contract {
    Contract {
        id: fresh(),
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
        acceptance: Vec::new(),
        architecture_reviews: None,
        related_files: None,
        status: ContractStatus::AwaitingApproval,
    }
}

/// A draft the validator must accept; every test mutates a copy of it.
fn draft() -> Draft {
    let prompt = stored_prompt(2);
    let requirements = vec![
        requirement(&prompt.id, &prompt.fragments[0].id, "render the standings"),
        requirement(
            &prompt.id,
            &prompt.fragments[1].id,
            "rank the teams by points",
        ),
    ];
    let command = criterion(
        &requirements[0].id,
        "the unit suite passes",
        AcceptanceCriterionKind::Command,
        true,
    );
    let review = criterion(
        &requirements[1].id,
        "a reviewer reads the report",
        AcceptanceCriterionKind::Review,
        false,
    );
    let mut standings = phase("Standings", 0);
    standings.acceptance_ids = vec![command.id.clone(), review.id.clone()];
    let mut contract = empty_contract();
    contract.prompt_ids = vec![prompt.id.clone()];
    let mut task = base_task("PA-T0001", &contract.id, &standings.id);
    task.requirement_ids = requirements.iter().map(|r| r.id.clone()).collect();
    task.read_scopes = vec![ReadScope {
        path: "src".to_owned(),
        kind: ReadScopeKind::Directory,
        operations: vec![
            ReadScopeOperationsItem::Read,
            ReadScopeOperationsItem::List,
            ReadScopeOperationsItem::Search,
        ],
    }];
    task.write_scopes = vec![write_scope(
        "src/standings.tsx",
        &[
            WriteScopeOperationsItem::Create,
            WriteScopeOperationsItem::Modify,
        ],
    )];
    task.acceptance = vec![command.id.clone(), review.id.clone()];
    standings.task_ids = vec![task.id.clone()];
    contract.requirements = requirements;
    contract.phases = vec![standings];
    contract.tasks = vec![task];
    let profile = VerificationProfile {
        id: "frontend".to_owned(),
        criterion_ids: vec![command.id.clone()],
        commands: vec![VerificationCommand {
            id: "unit".to_owned(),
            executable: "npm".to_owned(),
            argv: vec!["run".to_owned(), "test".to_owned()],
            cwd: "web".to_owned(),
            timeout_seconds: 600,
        }],
        prerequisites: vec!["dependencies installed".to_owned()],
        output_scopes: Vec::new(),
    };
    let command_criterion_id = command.id.clone();
    contract.acceptance = vec![command, review];
    Draft {
        contract,
        prompt,
        profiles: BTreeMap::from([(command_criterion_id.clone(), profile)]),
        command_criterion_id,
    }
}

fn write_scope(path: &str, operations: &[WriteScopeOperationsItem]) -> WriteScope {
    WriteScope {
        path: path.to_owned(),
        kind: WriteScopeKind::File,
        operations: operations.to_vec(),
    }
}

fn validate(source: &Draft) -> ContractValidation {
    validate_contract_draft(&source.contract, &source.prompt, &source.profiles)
}

fn codes(source: &Draft) -> Vec<String> {
    validate(source)
        .issues
        .into_iter()
        .map(|i| i.code)
        .collect()
}

#[track_caller]
fn assert_reports(source: &Draft, code: &str) {
    let found = codes(source);
    assert!(
        found.iter().any(|c| c == code),
        "{code} missing from {found:?}"
    );
}

#[track_caller]
fn assert_accepts(source: &Draft) {
    let result = validate(source);
    assert_eq!(result.issues, Vec::new());
    assert!(result.ok);
}

fn command_mut(source: &mut Draft) -> &mut VerificationCommand {
    let key = source.command_criterion_id.clone();
    &mut source.profiles.get_mut(&key).unwrap().commands[0]
}

// ── contract draft validation ────────────────────────────────────────────

#[test]
fn accepts_a_draft_whose_contract_prompt_and_profile_agree() {
    assert_accepts(&draft());
}

#[test]
fn leaves_the_contract_prompt_and_profiles_untouched() {
    let mut source = draft();
    source.contract.tasks[0].write_scopes[0].operations = Vec::new();
    let (contract, prompt, profiles) = (
        source.contract.clone(),
        source.prompt.clone(),
        source.profiles.clone(),
    );
    let _ = validate(&source);
    assert_eq!(
        (source.contract, source.prompt, source.profiles),
        (contract, prompt, profiles)
    );
}

#[test]
fn reports_the_base_graph_rules_it_does_not_restate() {
    let mut source = draft();
    let first_id = source.contract.tasks[0].id.clone();
    let mut second = source.contract.tasks[0].clone();
    second.id = fresh();
    second.code = "PA-T0002".to_owned();
    second.depends_on = vec![first_id];
    second.requirement_ids = Vec::new();
    second.acceptance = Vec::new();
    source.contract.tasks[0].depends_on = vec![second.id.clone()];
    source.contract.phases[0].task_ids.push(second.id.clone());
    source.contract.tasks.push(second);
    assert_reports(&source, "contract_dependency_cycle");
}

// ── prompt coverage ──────────────────────────────────────────────────────

#[test]
fn rejects_a_fragment_no_requirement_classifies() {
    let mut source = draft();
    source.contract.requirements[1].fragment_ids = Vec::new();
    assert_reports(&source, "prompt_fragment_uncovered");
    assert_reports(&source, "requirement_fragment_empty");
}

#[test]
fn rejects_a_fragment_two_requirements_claim() {
    let mut source = draft();
    source.contract.requirements[1].fragment_ids = vec![source.prompt.fragments[0].id.clone()];
    assert_reports(&source, "prompt_fragment_covered_twice");
}

#[test]
fn rejects_a_requirement_that_repeats_one_fragment() {
    let mut source = draft();
    let fragment = source.prompt.fragments[0].id.clone();
    source.contract.requirements[0].fragment_ids = vec![fragment.clone(), fragment];
    assert_reports(&source, "requirement_fragment_duplicated");
}

#[test]
fn rejects_a_requirement_pointing_at_a_fragment_of_another_prompt() {
    let mut source = draft();
    let stranger = stored_prompt(1);
    source.contract.requirements[0].fragment_ids = vec![stranger.fragments[0].id.clone()];
    assert_reports(&source, "requirement_fragment_unknown");
}

#[test]
fn rejects_a_requirement_that_belongs_to_another_prompt() {
    let mut source = draft();
    source.contract.requirements[0].prompt_id = fresh();
    assert_reports(&source, "requirement_prompt_unknown");
}

#[test]
fn rejects_a_contract_that_does_not_link_the_prompt_it_answers() {
    let mut source = draft();
    source.contract.prompt_ids = Vec::new();
    assert_reports(&source, "contract_prompt_missing");
}

#[test]
fn rejects_a_contract_that_lists_the_same_prompt_twice() {
    let mut source = draft();
    source.contract.prompt_ids = vec![source.prompt.id.clone(), source.prompt.id.clone()];
    assert_reports(&source, "contract_prompt_duplicated");
}

#[test]
fn rejects_a_prompt_that_was_split_into_no_fragments() {
    let mut source = draft();
    source.prompt.fragments = Vec::new();
    assert_reports(&source, "prompt_without_fragments");
}

// ── requirement links ────────────────────────────────────────────────────

#[test]
fn rejects_a_duplicated_requirement_id() {
    let mut source = draft();
    source.contract.requirements[1].id = source.contract.requirements[0].id.clone();
    assert_reports(&source, "requirement_id_duplicated");
}

#[test]
fn rejects_a_requirement_with_no_text() {
    let mut source = draft();
    source.contract.requirements[0].text = "   ".to_owned();
    assert_reports(&source, "requirement_text_empty");
}

#[test]
fn rejects_a_task_that_serves_an_unknown_requirement() {
    let mut source = draft();
    source.contract.tasks[0].requirement_ids = vec![fresh()];
    assert_reports(&source, "task_requirement_unknown");
}

#[test]
fn rejects_a_task_that_serves_no_requirement_at_all() {
    let mut source = draft();
    source.contract.tasks[0].requirement_ids = Vec::new();
    assert_reports(&source, "task_requirement_empty");
}

#[test]
fn rejects_an_acceptance_criterion_that_serves_an_unknown_requirement() {
    let mut source = draft();
    source.contract.acceptance[1].requirement_ids = vec![fresh()];
    assert_reports(&source, "criterion_requirement_unknown");
}

#[test]
fn rejects_an_acceptance_criterion_with_no_description() {
    let mut source = draft();
    source.contract.acceptance[0].description = String::new();
    assert_reports(&source, "criterion_description_empty");
}

// ── task, phase and contract cross-links ─────────────────────────────────

#[test]
fn rejects_a_task_that_belongs_to_another_contract() {
    let mut source = draft();
    source.contract.tasks[0].contract_id = fresh();
    assert_reports(&source, "task_contract_mismatch");
}

#[test]
fn rejects_a_task_in_an_unknown_phase() {
    let mut source = draft();
    source.contract.tasks[0].phase_id = fresh();
    assert_reports(&source, "task_phase_unknown");
}

#[test]
fn rejects_a_phase_listing_a_task_that_is_not_in_the_contract() {
    let mut source = draft();
    source.contract.phases[0].task_ids = vec![fresh()];
    assert_reports(&source, "phase_task_unknown");
}

#[test]
fn rejects_a_task_no_phase_lists() {
    let mut source = draft();
    source.contract.phases[0].task_ids = Vec::new();
    assert_reports(&source, "task_phase_unlisted");
}

#[test]
fn rejects_a_task_two_phases_claim() {
    let mut source = draft();
    let mut polish = phase("Polish", 1);
    polish.task_ids = vec![source.contract.tasks[0].id.clone()];
    source.contract.phases.push(polish);
    assert_reports(&source, "phase_task_duplicated");
}

#[test]
fn rejects_a_phase_listing_a_task_that_declares_another_phase() {
    let mut source = draft();
    let task_id = source.contract.tasks[0].id.clone();
    source.contract.phases[0].task_ids = vec![fresh(), task_id];
    source.contract.tasks[0].phase_id = fresh();
    assert_reports(&source, "phase_task_mismatch");
}

#[test]
fn rejects_a_duplicated_task_id() {
    let mut source = draft();
    let mut copy = source.contract.tasks[0].clone();
    copy.code = "PA-T0002".to_owned();
    source.contract.tasks.push(copy);
    assert_reports(&source, "task_id_duplicated");
}

#[test]
fn rejects_duplicate_phase_ordinals() {
    let mut source = draft();
    source.contract.phases.push(phase("Polish", 0));
    assert_reports(&source, "phase_ordinal_duplicated");
}

#[test]
fn rejects_a_phase_ordinal_that_is_not_a_whole_number_of_at_least_zero() {
    // Node's case uses 1.5; an i64 ordinal cannot hold it, so the negative half of the rule is
    // what is left to check here.
    let mut source = draft();
    source.contract.phases[0].ordinal = -1;
    assert_reports(&source, "phase_ordinal_invalid");
}

#[test]
fn rejects_phases_listed_out_of_order() {
    let mut source = draft();
    source.contract.phases[0].ordinal = 1;
    source.contract.phases.push(phase("Polish", 0));
    assert_reports(&source, "phase_ordinal_unordered");
}

#[test]
fn rejects_a_duplicated_phase_id() {
    let mut source = draft();
    let copy = source.contract.phases[0].clone();
    source.contract.phases.push(copy);
    assert_reports(&source, "phase_id_duplicated");
}

#[test]
fn rejects_an_acceptance_criterion_no_phase_lists() {
    let mut source = draft();
    source.contract.phases[0].acceptance_ids = Vec::new();
    assert_reports(&source, "criterion_phase_unlisted");
}

#[test]
fn rejects_a_phase_listing_the_same_acceptance_criterion_twice() {
    let mut source = draft();
    let first = source.contract.phases[0].acceptance_ids[0].clone();
    source.contract.phases[0].acceptance_ids = vec![first.clone(), first];
    assert_reports(&source, "phase_criterion_duplicated");
}

#[test]
fn rejects_a_phase_listing_an_acceptance_criterion_the_contract_does_not_define() {
    let mut source = draft();
    source.contract.phases[0].acceptance_ids = vec![fresh()];
    assert_reports(&source, "phase_criterion_unknown");
}

#[test]
fn rejects_a_task_verifying_an_unknown_acceptance_criterion() {
    let mut source = draft();
    source.contract.tasks[0].acceptance = vec![fresh()];
    assert_reports(&source, "task_criterion_unknown");
}

#[test]
fn rejects_a_task_that_verifies_a_criterion_owned_by_another_phase() {
    let mut source = draft();
    let moved = source.contract.acceptance[1].id.clone();
    source.contract.phases[0].acceptance_ids = vec![source.contract.acceptance[0].id.clone()];
    let mut polish = phase("Polish", 1);
    polish.acceptance_ids = vec![moved.clone()];
    source.contract.phases.push(polish);
    source.contract.tasks[0].acceptance = vec![moved];
    assert_reports(&source, "task_criterion_phase_mismatch");
}

// ── verification commands ────────────────────────────────────────────────

#[test]
fn rejects_a_required_command_criterion_with_no_configured_profile() {
    let mut source = draft();
    source.profiles.clear();
    assert_reports(&source, "criterion_verification_profile_missing");
}

#[test]
fn refuses_a_required_review_or_surface_criterion_which_no_evidence_can_ever_pass() {
    for kind in [
        AcceptanceCriterionKind::Review,
        AcceptanceCriterionKind::Surface,
    ] {
        let mut source = draft();
        source.profiles.clear();
        source.contract.acceptance[0].kind = kind;
        source.contract.acceptance[0].required = true;
        assert_reports(&source, "criterion_required_without_command");
    }
}

#[test]
fn accepts_an_optional_review_criterion_as_a_note_beside_a_required_command() {
    let mut source = draft();
    let mut note = source.contract.acceptance[0].clone();
    note.id = "99999999-9999-4999-8999-999999999999".to_owned();
    note.kind = AcceptanceCriterionKind::Review;
    note.required = false;
    source.contract.acceptance.push(note);
    let found = codes(&source);
    assert!(
        !found
            .iter()
            .any(|c| c == "criterion_required_without_command")
    );
    assert!(!found.iter().any(|c| c == "task_without_required_command"));
}

#[test]
fn refuses_a_task_held_only_to_optional_criteria_which_would_pass_with_no_evidence() {
    let mut source = draft();
    source.profiles.clear();
    source.contract.acceptance[0].kind = AcceptanceCriterionKind::Review;
    source.contract.acceptance[0].required = false;
    assert_reports(&source, "task_without_required_command");
}

#[test]
fn does_not_ask_an_optional_command_criterion_for_a_profile() {
    let mut source = draft();
    source.profiles.clear();
    source.contract.acceptance[0].required = false;
    assert!(
        !codes(&source)
            .iter()
            .any(|c| c == "criterion_verification_profile_missing")
    );
}

#[test]
fn rejects_a_profile_that_runs_no_command() {
    let mut source = draft();
    let key = source.command_criterion_id.clone();
    source.profiles.get_mut(&key).unwrap().commands.clear();
    assert_reports(&source, "verification_profile_without_commands");
}

#[test]
fn rejects_a_profile_keyed_by_a_criterion_it_does_not_claim() {
    let mut source = draft();
    let profile = source
        .profiles
        .remove(&source.command_criterion_id)
        .unwrap();
    source
        .profiles
        .insert(source.contract.acceptance[1].id.clone(), profile);
    assert_reports(&source, "verification_profile_key_unmatched");
}

#[test]
fn rejects_two_profiles_claiming_the_same_required_criterion() {
    let mut source = draft();
    let first = source.command_criterion_id.clone();
    let second = source.contract.acceptance[1].id.clone();
    let profile = source.profiles[&first].clone();
    let mut one = profile.clone();
    one.criterion_ids = vec![first.clone(), second.clone()];
    let mut other = profile;
    other.id = "backend".to_owned();
    other.criterion_ids = vec![second.clone(), first.clone()];
    source.profiles = BTreeMap::from([(first, one), (second, other)]);
    assert_reports(&source, "criterion_verification_profile_ambiguous");
}

#[test]
fn accepts_one_profile_keyed_to_several_criteria() {
    let mut source = draft();
    let first = source.command_criterion_id.clone();
    let second = source.contract.acceptance[1].id.clone();
    let mut shared = source.profiles[&first].clone();
    shared.criterion_ids = vec![first.clone(), second.clone()];
    source.profiles = BTreeMap::from([(first, shared.clone()), (second, shared)]);
    assert_accepts(&source);
}

#[test]
fn rejects_a_profile_claiming_a_criterion_the_company_never_keyed() {
    let mut source = draft();
    let key = source.command_criterion_id.clone();
    source.profiles.get_mut(&key).unwrap().criterion_ids = vec![key.clone(), fresh()];
    assert_reports(&source, "verification_profile_criterion_unknown");
}

#[test]
fn accepts_a_profile_shared_with_criteria_another_contract_keyed() {
    let mut source = draft();
    let key = source.command_criterion_id.clone();
    let elsewhere = fresh();
    let mut shared = source.profiles[&key].clone();
    shared.criterion_ids = vec![key.clone(), elsewhere.clone()];
    source.profiles = BTreeMap::from([(key, shared.clone()), (elsewhere, shared)]);
    assert_accepts(&source);
}

#[test]
fn ignores_verification_profiles_that_belong_to_another_contract() {
    let mut source = draft();
    let elsewhere = fresh();
    source.profiles.insert(
        elsewhere.clone(),
        VerificationProfile {
            id: "legacy".to_owned(),
            criterion_ids: vec![elsewhere],
            commands: Vec::new(),
            prerequisites: Vec::new(),
            output_scopes: Vec::new(),
        },
    );
    assert_accepts(&source);
}

#[test]
fn accepts_the_workspace_root_as_a_command_working_directory() {
    let mut source = draft();
    command_mut(&mut source).cwd = ".".to_owned();
    assert_accepts(&source);
}

#[test]
fn rejects_a_verification_command_with_each_malformed_field() {
    type Patch = fn(&mut VerificationCommand);
    let cases: [(&str, Patch, &str); 13] = [
        (
            "an empty executable",
            |c| c.executable = String::new(),
            "verification_command_executable_empty",
        ),
        (
            "an empty argument",
            |c| c.argv = vec!["run".to_owned(), String::new()],
            "verification_command_argv_invalid",
        ),
        (
            "an absolute working directory",
            |c| c.cwd = "/srv/app".to_owned(),
            "verification_command_cwd_absolute",
        ),
        (
            "a drive-prefixed working directory",
            |c| c.cwd = "C:/srv/app".to_owned(),
            "verification_command_cwd_drive_prefix",
        ),
        (
            "a working directory outside the workspace",
            |c| c.cwd = "../elsewhere".to_owned(),
            "verification_command_cwd_traversal",
        ),
        (
            "a working directory with an empty segment",
            |c| c.cwd = "web//app".to_owned(),
            "verification_command_cwd_segment_empty",
        ),
        (
            "a backslash working directory",
            |c| c.cwd = "web\\app".to_owned(),
            "verification_command_cwd_not_normalized",
        ),
        (
            "no working directory",
            |c| c.cwd = String::new(),
            "verification_command_cwd_empty",
        ),
        (
            "a zero timeout",
            |c| c.timeout_seconds = 0,
            "verification_command_timeout_invalid",
        ),
        (
            "a negative timeout",
            |c| c.timeout_seconds = -30,
            "verification_command_timeout_invalid",
        ),
        // Node's "unbounded" case is Infinity; the bound itself is what an i64 can break.
        (
            "a timeout past one day",
            |c| c.timeout_seconds = 86_401,
            "verification_command_timeout_invalid",
        ),
        (
            "a missing command id",
            |c| c.id = String::new(),
            "verification_command_id_empty",
        ),
        (
            "a control character in the working directory",
            |c| c.cwd = "web\u{0}app".to_owned(),
            "verification_command_cwd_not_normalized",
        ),
    ];
    for (label, patch, code) in cases {
        let mut source = draft();
        patch(command_mut(&mut source));
        let found = codes(&source);
        assert!(
            found.iter().any(|c| c == code),
            "{label}: {code} missing from {found:?}"
        );
    }
}

#[test]
fn rejects_two_commands_of_one_profile_sharing_an_id() {
    let mut source = draft();
    let key = source.command_criterion_id.clone();
    let commands = &mut source.profiles.get_mut(&key).unwrap().commands;
    let mut copy = commands[0].clone();
    copy.argv = vec!["run".to_owned(), "build".to_owned()];
    commands.push(copy);
    assert_reports(&source, "verification_command_id_duplicated");
}

// ── scope paths and operations ───────────────────────────────────────────

#[test]
fn rejects_a_write_scope_with_each_malformed_path() {
    let cases = [
        (
            "an absolute path",
            "/etc/passwd",
            "write_scope_path_absolute",
        ),
        (
            "a drive-prefixed path",
            "C:/Windows/system32",
            "write_scope_path_drive_prefix",
        ),
        (
            "a parent traversal",
            "../secrets",
            "write_scope_path_traversal",
        ),
        (
            "a current-directory segment",
            "./src",
            "write_scope_path_traversal",
        ),
        (
            "an empty segment",
            "src//standings.tsx",
            "write_scope_path_segment_empty",
        ),
        (
            "a backslash separator",
            "src\\standings.tsx",
            "write_scope_path_not_normalized",
        ),
        ("an empty path", "", "write_scope_path_empty"),
        (
            "surrounding whitespace",
            " src/standings.tsx ",
            "write_scope_path_not_normalized",
        ),
    ];
    for (label, path, code) in cases {
        let mut source = draft();
        source.contract.tasks[0].write_scopes =
            vec![write_scope(path, &[WriteScopeOperationsItem::Create])];
        let found = codes(&source);
        assert!(
            found.iter().any(|c| c == code),
            "{label}: {code} missing from {found:?}"
        );
    }
}

#[test]
fn rejects_a_read_scope_with_each_malformed_path() {
    let cases = [
        (
            "an absolute path",
            "/etc/shadow",
            "read_scope_path_absolute",
        ),
        (
            "a parent traversal",
            "../secrets",
            "read_scope_path_traversal",
        ),
        (
            "an empty segment",
            "src//lib",
            "read_scope_path_segment_empty",
        ),
    ];
    for (label, path, code) in cases {
        let mut source = draft();
        source.contract.tasks[0].read_scopes = vec![ReadScope {
            path: path.to_owned(),
            kind: ReadScopeKind::Directory,
            operations: vec![ReadScopeOperationsItem::Read],
        }];
        let found = codes(&source);
        assert!(
            found.iter().any(|c| c == code),
            "{label}: {code} missing from {found:?}"
        );
    }
}

#[test]
fn rejects_a_scope_that_declares_no_operations() {
    let mut source = draft();
    source.contract.tasks[0].write_scopes = vec![write_scope("src/standings.tsx", &[])];
    assert_reports(&source, "write_scope_operations_empty");
}

#[test]
fn rejects_a_scope_that_repeats_one_operation() {
    let mut source = draft();
    source.contract.tasks[0].write_scopes = vec![write_scope(
        "src/standings.tsx",
        &[
            WriteScopeOperationsItem::Create,
            WriteScopeOperationsItem::Create,
        ],
    )];
    assert_reports(&source, "write_scope_operation_duplicated");
}

#[test]
fn rejects_the_same_scope_declared_twice_on_one_task() {
    let mut source = draft();
    let mut directory = write_scope("src/standings.tsx", &[WriteScopeOperationsItem::Modify]);
    directory.kind = WriteScopeKind::Directory;
    source.contract.tasks[0].write_scopes = vec![
        write_scope("src/standings.tsx", &[WriteScopeOperationsItem::Create]),
        directory,
    ];
    assert_reports(&source, "write_scope_duplicated");
}

#[test]
fn the_wire_types_refuse_the_shapes_node_checks_by_hand() {
    // Node's criterion_kind_invalid, *_operation_invalid, *_kind_invalid, argv-not-a-list and
    // fractional-timeout cases cannot be built here: serde refuses them on the way in.
    let kind = serde_json::json!({"id": "c", "requirementIds": [], "description": "d", "kind": "vibes", "required": true});
    assert!(serde_json::from_value::<AcceptanceCriterion>(kind).is_err());
    let read_on_write =
        serde_json::json!({"path": "src", "kind": "file", "operations": ["create", "read"]});
    assert!(serde_json::from_value::<WriteScope>(read_on_write).is_err());
    let folder = serde_json::json!({"path": "src", "kind": "folder", "operations": ["read"]});
    assert!(serde_json::from_value::<ReadScope>(folder).is_err());
    let fractional = serde_json::json!({"id": "u", "executable": "npm", "argv": [], "cwd": ".", "timeoutSeconds": 1.5});
    assert!(serde_json::from_value::<VerificationCommand>(fractional).is_err());
    let argv = serde_json::json!({"id": "u", "executable": "npm", "argv": "run test", "cwd": ".", "timeoutSeconds": 5});
    assert!(serde_json::from_value::<VerificationCommand>(argv).is_err());
}

// ── companyWorkflow.validateContract / detectDependencyCycles ────────────

fn graph_task(code: &str) -> Task {
    let mut task = base_task(code, &fresh(), &fresh());
    task.title = code.to_owned();
    task.acceptance = vec!["built and reviewed".to_owned()];
    task.route_reason = "test".to_owned();
    task
}

fn graph_contract(tasks: Vec<Task>) -> Contract {
    let mut contract = empty_contract();
    contract.tasks = tasks;
    contract
}

fn issue_codes(result: &ContractValidation) -> Vec<&str> {
    result.issues.iter().map(|i| i.code.as_str()).collect()
}

#[test]
fn rejects_a_dependency_cycle_instead_of_scheduling_it() {
    // Two independent 2-cycles: a <-> cyclic_b and b <-> cyclic_a.
    let mut a = graph_task("PA-T0001");
    let mut b = graph_task("PA-T0002");
    let mut cyclic_a = graph_task("PA-T0003");
    let mut cyclic_b = graph_task("PA-T0004");
    cyclic_a.depends_on = vec![b.id.clone()];
    cyclic_b.depends_on = vec![a.id.clone()];
    a.depends_on = vec![cyclic_b.id.clone()];
    b.depends_on = vec![cyclic_a.id.clone()];
    let tasks = vec![a, b, cyclic_a, cyclic_b];

    let result = validate_contract(&graph_contract(tasks.clone()));
    assert!(!result.ok);
    assert!(issue_codes(&result).contains(&"contract_dependency_cycle"));
    let mut cycle = detect_dependency_cycles(&tasks);
    cycle.sort();
    assert_eq!(cycle, ["PA-T0001", "PA-T0002", "PA-T0003", "PA-T0004"]);
}

#[test]
fn reports_only_the_members_of_a_cycle_not_the_tasks_leading_into_it() {
    let mut entry = graph_task("PA-T0001");
    let mut x = graph_task("PA-T0002");
    let mut y = graph_task("PA-T0003");
    entry.depends_on = vec![x.id.clone()];
    x.depends_on = vec![y.id.clone()];
    y.depends_on = vec![x.id.clone()];
    assert_eq!(
        detect_dependency_cycles(&[entry, x, y]),
        ["PA-T0002", "PA-T0003"]
    );
}

#[test]
fn reports_a_task_whose_dependency_is_not_in_the_contract() {
    let mut orphan = graph_task("PA-T0001");
    orphan.depends_on = vec![fresh()];
    let result = validate_contract(&graph_contract(vec![orphan]));
    assert!(issue_codes(&result).contains(&"task_dependency_unknown"));
}

#[test]
fn rejects_a_task_whose_acceptance_is_empty_and_a_criterion_with_no_requirement() {
    let mut task = graph_task("PA-T0001");
    task.acceptance = Vec::new();
    let mut contract = graph_contract(vec![task]);
    let mut orphan = criterion(
        "r",
        "verification passes",
        AcceptanceCriterionKind::Command,
        true,
    );
    orphan.requirement_ids = Vec::new();
    contract.acceptance = vec![orphan];
    let result = validate_contract(&contract);
    assert!(!result.ok);
    let found = issue_codes(&result);
    assert!(found.contains(&"task_acceptance_empty"));
    assert!(found.contains(&"criterion_without_requirement"));
}

#[test]
fn reports_a_duplicated_task_code_and_a_requirement_no_task_plans() {
    let first = graph_task("PA-T0001");
    let second = graph_task("PA-T0001");
    let mut contract = graph_contract(vec![first, second]);
    contract.requirements = vec![requirement("p", "f", "nobody planned this")];
    let found = validate_contract(&contract);
    assert!(issue_codes(&found).contains(&"task_code_duplicated"));
    assert!(issue_codes(&found).contains(&"requirement_without_task"));
}

#[test]
fn accepts_a_contract_whose_tasks_form_a_dag_with_covered_criteria() {
    let requirement = requirement("p", "f", "do it");
    let mut first = graph_task("PA-T0001");
    first.requirement_ids = vec![requirement.id.clone()];
    let mut second = graph_task("PA-T0002");
    second.depends_on = vec![first.id.clone()];
    second.requirement_ids = vec![requirement.id.clone()];
    let covered = criterion(
        &requirement.id,
        "verification passes",
        AcceptanceCriterionKind::Command,
        true,
    );
    let mut contract = graph_contract(vec![first, second]);
    contract.requirements = vec![requirement];
    contract.acceptance = vec![covered];
    let result = validate_contract(&contract);
    assert!(result.ok);
    assert_eq!(result.issues, Vec::new());
}

#[test]
fn an_issue_serializes_with_node_field_names_and_no_empty_links() {
    let mut source = draft();
    source.contract.tasks[0].requirement_ids = Vec::new();
    let result = validate(&source);
    let issue = result
        .issues
        .iter()
        .find(|i| i.code == "task_requirement_empty")
        .unwrap();
    assert_eq!(
        serde_json::to_value(issue).unwrap(),
        serde_json::json!({
            "code": "task_requirement_empty",
            "message": "Task PA-T0001 serves no requirement.",
            "taskCode": "PA-T0001"
        })
    );
}
