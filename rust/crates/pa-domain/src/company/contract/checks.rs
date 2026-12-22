//! Prompt link, requirement coverage, acceptance criteria and verification profiles.

use std::collections::{BTreeMap, HashMap, HashSet};

use pa_protocol::messages::{
    AcceptanceCriterionKind, CompanyPrompt, Contract, Requirement, VerificationCommand,
    VerificationProfile,
};

use super::ContractIssue;
use super::paths::classify_workspace_path;
use crate::company::session_files::js_trim;

/// A verification command that asks to run for a day is a typo, not a suite.
const MAX_VERIFICATION_TIMEOUT_SECONDS: i64 = 86_400;
/// Characters of requirement text kept in a correction message (`text.slice(0, 60)`).
const LABEL_UTF16_UNITS: usize = 60;

/// Ids in first-seen order, like the keys of a JS `Map`.
#[derive(Default)]
pub(super) struct OrderedIds<'a> {
    order: Vec<&'a str>,
    set: HashSet<&'a str>,
}

impl<'a> OrderedIds<'a> {
    /// Adds an id; false when it was already present.
    fn insert(&mut self, id: &'a str) -> bool {
        let added = self.set.insert(id);
        if added {
            self.order.push(id);
        }
        added
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.order.iter().copied()
    }
}

/// The wire name of a criterion kind, as Node prints it.
fn kind_name(kind: AcceptanceCriterionKind) -> &'static str {
    match kind {
        AcceptanceCriterionKind::Command => "command",
        AcceptanceCriterionKind::Surface => "surface",
        AcceptanceCriterionKind::Review => "review",
    }
}

/// Human label for a requirement that has to stay legible in a correction.
fn requirement_label(requirement: &Requirement) -> String {
    let text = js_trim(&requirement.text);
    if text.is_empty() {
        return requirement.id.clone();
    }
    let mut units = 0;
    let clipped: String = text
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= LABEL_UTF16_UNITS
        })
        .collect();
    format!("\"{clipped}\"")
}

pub(super) fn validate_prompt_link(
    contract: &Contract,
    prompt: &CompanyPrompt,
    issues: &mut Vec<ContractIssue>,
) {
    if !contract.prompt_ids.contains(&prompt.id) {
        issues.push(ContractIssue::new(
            "contract_prompt_missing",
            format!(
                "The Contract does not list prompt {}, which is the request it was written for.",
                prompt.id
            ),
        ));
    }
    let mut linked = HashSet::new();
    for prompt_id in &contract.prompt_ids {
        if !linked.insert(prompt_id) {
            issues.push(ContractIssue::new(
                "contract_prompt_duplicated",
                format!("The Contract lists prompt {prompt_id} more than once."),
            ));
        }
    }
    if prompt.fragments.is_empty() {
        issues.push(ContractIssue::new(
            "prompt_without_fragments",
            format!(
                "Prompt {} was split into no fragments, so nothing here can be checked against the request.",
                prompt.id
            ),
        ));
    }
    let mut seen = HashSet::new();
    for fragment in &prompt.fragments {
        if !seen.insert(&fragment.id) {
            issues.push(ContractIssue::new(
                "prompt_fragment_duplicated",
                format!(
                    "Prompt fragment {} appears twice, so its coverage cannot be counted.",
                    fragment.id
                ),
            ));
        }
    }
}

/// Every fragment must be classified, and classified once.
pub(super) fn validate_requirements(
    contract: &Contract,
    prompt: &CompanyPrompt,
    issues: &mut Vec<ContractIssue>,
) {
    let fragment_ids: HashSet<&str> = prompt.fragments.iter().map(|f| f.id.as_str()).collect();
    let mut owners: HashMap<&str, HashSet<&str>> = HashMap::new();
    let mut requirement_ids = HashSet::new();
    for requirement in &contract.requirements {
        let id = requirement.id.as_str();
        if !requirement_ids.insert(id) {
            issues.push(
                ContractIssue::new(
                    "requirement_id_duplicated",
                    format!("Requirement id {id} is used by more than one requirement."),
                )
                .requirement(id),
            );
        }
        if js_trim(&requirement.text).is_empty() {
            issues.push(
                ContractIssue::new(
                    "requirement_text_empty",
                    "A requirement has no text to read.",
                )
                .requirement(id),
            );
        }
        let label = requirement_label(requirement);
        if requirement.prompt_id != prompt.id {
            issues.push(
                ContractIssue::new(
                    "requirement_prompt_unknown",
                    format!(
                        "Requirement {label} belongs to prompt {}, not to the prompt this Contract answers.",
                        requirement.prompt_id
                    ),
                )
                .requirement(id),
            );
            continue;
        }
        if requirement.fragment_ids.is_empty() {
            issues.push(
                ContractIssue::new(
                    "requirement_fragment_empty",
                    format!("Requirement {label} classifies none of the prompt fragments."),
                )
                .requirement(id),
            );
        }
        let mut seen = HashSet::new();
        for fragment_id in &requirement.fragment_ids {
            if !seen.insert(fragment_id.as_str()) {
                issues.push(
                    ContractIssue::new(
                        "requirement_fragment_duplicated",
                        format!("Requirement {label} lists fragment {fragment_id} twice."),
                    )
                    .requirement(id),
                );
                continue;
            }
            if !fragment_ids.contains(fragment_id.as_str()) {
                issues.push(
                    ContractIssue::new(
                        "requirement_fragment_unknown",
                        format!(
                            "Requirement {label} lists fragment {fragment_id}, which is not a fragment of prompt {}.",
                            prompt.id
                        ),
                    )
                    .requirement(id),
                );
                continue;
            }
            owners.entry(fragment_id.as_str()).or_default().insert(id);
        }
    }
    for fragment in &prompt.fragments {
        let ordinal = fragment.ordinal + 1;
        match owners.get(fragment.id.as_str()).map_or(0, HashSet::len) {
            0 => issues.push(ContractIssue::new(
                "prompt_fragment_uncovered",
                format!("Prompt fragment {ordinal} is not classified by any requirement."),
            )),
            1 => {}
            count => issues.push(ContractIssue::new(
                "prompt_fragment_covered_twice",
                format!(
                    "Prompt fragment {ordinal} is claimed by {count} requirements, so the plan disagrees with itself."
                ),
            )),
        }
    }
}

/// Criterion ids, descriptions and requirement links; returns the criterion ids in order.
pub(super) fn validate_criteria<'a>(
    contract: &'a Contract,
    requirement_ids: &HashSet<&str>,
    issues: &mut Vec<ContractIssue>,
) -> OrderedIds<'a> {
    let mut by_id = OrderedIds::default();
    for criterion in &contract.acceptance {
        let id = criterion.id.as_str();
        let description = &criterion.description;
        if !by_id.insert(id) {
            issues.push(
                ContractIssue::new(
                    "criterion_id_duplicated",
                    format!("Acceptance criterion id {id} is used by more than one criterion."),
                )
                .criterion(id),
            );
        }
        if js_trim(description).is_empty() {
            issues.push(
                ContractIssue::new(
                    "criterion_description_empty",
                    "An acceptance criterion has no description.",
                )
                .criterion(id),
            );
        }
        let mut seen = HashSet::new();
        for requirement_id in &criterion.requirement_ids {
            if !seen.insert(requirement_id.as_str()) {
                issues.push(
                    ContractIssue::new(
                        "criterion_requirement_duplicated",
                        format!(
                            "Acceptance criterion \"{description}\" lists requirement {requirement_id} twice."
                        ),
                    )
                    .criterion(id)
                    .requirement(requirement_id),
                );
                continue;
            }
            if !requirement_ids.contains(requirement_id.as_str()) {
                issues.push(
                    ContractIssue::new(
                        "criterion_requirement_unknown",
                        format!(
                            "Acceptance criterion \"{description}\" refers to requirement {requirement_id}, which this Contract does not define."
                        ),
                    )
                    .criterion(id)
                    .requirement(requirement_id),
                );
            }
        }
    }
    by_id
}

/// Profiles are keyed by acceptance criterion id; the claims on a criterion are counted per
/// profile value (see the module Decisions).
pub(super) fn validate_verification(
    contract: &Contract,
    criteria: &OrderedIds<'_>,
    profiles: &BTreeMap<String, VerificationProfile>,
    issues: &mut Vec<ContractIssue>,
) {
    let claimants = validate_profiles(criteria, profiles, issues);
    for criterion in contract.acceptance.iter().filter(|c| c.required) {
        let description = &criterion.description;
        if criterion.kind != AcceptanceCriterionKind::Command {
            issues.push(
                ContractIssue::new(
                    "criterion_required_without_command",
                    format!(
                        "Acceptance criterion \"{description}\" is {} and required, but only a command criterion can be proven. Make it required: false, or bind a command criterion to a verification profile.",
                        kind_name(criterion.kind)
                    ),
                )
                .criterion(&criterion.id),
            );
            continue;
        }
        match claimants.get(criterion.id.as_str()).map_or(0, Vec::len) {
            0 => issues.push(
                ContractIssue::new(
                    "criterion_verification_profile_missing",
                    format!(
                        "Required command criterion \"{description}\" has no verification profile configured to run it."
                    ),
                )
                .criterion(&criterion.id),
            ),
            1 => {}
            count => issues.push(
                ContractIssue::new(
                    "criterion_verification_profile_ambiguous",
                    format!(
                        "Required command criterion \"{description}\" is claimed by {count} verification profiles, so it does not resolve to exactly one."
                    ),
                )
                .criterion(&criterion.id),
            ),
        }
    }
    // A task whose criteria are all optional would pass with no evidence at all.
    let provable: HashSet<&str> = contract
        .acceptance
        .iter()
        .filter(|c| c.required && c.kind == AcceptanceCriterionKind::Command)
        .map(|c| c.id.as_str())
        .collect();
    for task in &contract.tasks {
        if task
            .acceptance
            .iter()
            .any(|id| provable.contains(id.as_str()))
        {
            continue;
        }
        issues.push(ContractIssue::new(
            "task_without_required_command",
            format!(
                "Task \"{}\" has no required command criterion, so nothing could ever prove it done.",
                task.title
            ),
        ));
    }
}

/// The per-profile rules; returns, per criterion id, the distinct profiles claiming it.
fn validate_profiles<'a>(
    criteria: &OrderedIds<'_>,
    profiles: &'a BTreeMap<String, VerificationProfile>,
    issues: &mut Vec<ContractIssue>,
) -> HashMap<&'a str, Vec<&'a VerificationProfile>> {
    let mut claimants: HashMap<&str, Vec<&VerificationProfile>> = HashMap::new();
    for (key, profile) in profiles {
        let criterion_ids = &profile.criterion_ids;
        // A profile serving no criterion of this contract is another contract's business.
        if !criterion_ids.iter().any(|id| criteria.contains(id)) {
            continue;
        }
        if !criterion_ids.contains(key) {
            issues.push(ContractIssue::new(
                "verification_profile_key_unmatched",
                format!(
                    "Verification profile \"{}\" is keyed by {key} but does not claim that criterion.",
                    profile.id
                ),
            ));
        }
        for criterion_id in criterion_ids {
            if !criteria.contains(criterion_id) && !profiles.contains_key(criterion_id) {
                issues.push(ContractIssue::new(
                    "verification_profile_criterion_unknown",
                    format!(
                        "Verification profile \"{}\" claims acceptance criterion {criterion_id}, which this Contract does not define and the company never keyed.",
                        profile.id
                    ),
                ));
            }
            let claiming = claimants.entry(criterion_id.as_str()).or_default();
            if !claiming.contains(&profile) {
                claiming.push(profile);
            }
        }
        if profile.commands.is_empty() {
            issues.push(ContractIssue::new(
                "verification_profile_without_commands",
                format!(
                    "Verification profile \"{}\" runs no command, so it can produce no evidence.",
                    profile.id
                ),
            ));
        }
        let mut command_ids = HashSet::new();
        for command in &profile.commands {
            validate_command(command, &profile.id, &mut command_ids, issues);
        }
    }
    claimants
}

fn validate_command<'a>(
    command: &'a VerificationCommand,
    profile_id: &str,
    seen_ids: &mut HashSet<&'a str>,
    issues: &mut Vec<ContractIssue>,
) {
    let id = command.id.as_str();
    if id.is_empty() {
        issues.push(ContractIssue::new(
            "verification_command_id_empty",
            format!("A command of verification profile \"{profile_id}\" has no id."),
        ));
    } else if seen_ids.contains(id) {
        issues.push(ContractIssue::new(
            "verification_command_id_duplicated",
            format!("Verification profile \"{profile_id}\" has two commands with id {id}."),
        ));
    }
    seen_ids.insert(id);
    if js_trim(&command.executable).is_empty() {
        issues.push(ContractIssue::new(
            "verification_command_executable_empty",
            format!(
                "Command {id} of verification profile \"{profile_id}\" names no executable to run."
            ),
        ));
    }
    if command.argv.iter().any(String::is_empty) {
        issues.push(ContractIssue::new(
            "verification_command_argv_invalid",
            format!(
                "Command {id} of verification profile \"{profile_id}\" has empty or non-text arguments."
            ),
        ));
    }
    let cwd = command.cwd.as_str();
    // "." is the workspace root: the one path that is relative by definition.
    if let Some(problem) = (cwd != ".").then(|| classify_workspace_path(cwd)).flatten() {
        issues.push(ContractIssue::new(
            format!("verification_command_cwd_{}", problem.code()),
            format!(
                "Command {id} of verification profile \"{profile_id}\" runs in \"{cwd}\", which {}.",
                problem.detail()
            ),
        ));
    }
    if !(1..=MAX_VERIFICATION_TIMEOUT_SECONDS).contains(&command.timeout_seconds) {
        issues.push(ContractIssue::new(
            "verification_command_timeout_invalid",
            format!(
                "Command {id} of verification profile \"{profile_id}\" must time out after a whole number of seconds between 1 and {MAX_VERIFICATION_TIMEOUT_SECONDS}."
            ),
        ));
    }
}
