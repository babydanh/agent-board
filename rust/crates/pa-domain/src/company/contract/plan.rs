//! Phases, tasks, their cross-links and their workspace scopes.

use std::collections::{HashMap, HashSet};

use pa_protocol::messages::{Contract, ReadScopeOperationsItem, Task, WriteScopeOperationsItem};

use super::ContractIssue;
use super::checks::OrderedIds;
use super::paths::classify_workspace_path;

fn validate_phases<'a>(
    contract: &'a Contract,
    issues: &mut Vec<ContractIssue>,
) -> HashSet<&'a str> {
    let mut phase_ids = HashSet::new();
    let mut ordinals = HashSet::new();
    let mut previous: Option<i64> = None;
    for phase in &contract.phases {
        let id = &phase.id;
        if !phase_ids.insert(id.as_str()) {
            issues.push(ContractIssue::new(
                "phase_id_duplicated",
                format!("Phase id {id} is used by more than one phase."),
            ));
        }
        if crate::company::session_files::js_trim(&phase.title).is_empty() {
            issues.push(ContractIssue::new(
                "phase_title_empty",
                format!("Phase {id} has no title."),
            ));
        }
        let ordinal = phase.ordinal;
        if ordinal < 0 {
            issues.push(ContractIssue::new(
                "phase_ordinal_invalid",
                format!(
                    "Phase {id} has ordinal {ordinal}, which is not a whole number of at least zero."
                ),
            ));
            continue;
        }
        if !ordinals.insert(ordinal) {
            issues.push(ContractIssue::new(
                "phase_ordinal_duplicated",
                format!(
                    "Two phases claim ordinal {ordinal}, so the order between them is undefined."
                ),
            ));
        }
        if let Some(before) = previous.filter(|&before| ordinal < before) {
            issues.push(ContractIssue::new(
                "phase_ordinal_unordered",
                format!("Phase {id} has ordinal {ordinal} but follows ordinal {before}."),
            ));
        }
        previous = Some(ordinal);
    }
    phase_ids
}

/// A task belongs to exactly one phase; returns the ids of the tasks some phase claims.
fn validate_phase_tasks<'a>(
    contract: &'a Contract,
    tasks_by_id: &HashMap<&str, &Task>,
    issues: &mut Vec<ContractIssue>,
) -> HashSet<&'a str> {
    let mut claimed = HashSet::new();
    for phase in &contract.phases {
        let mut seen = HashSet::new();
        for task_id in &phase.task_ids {
            if !seen.insert(task_id.as_str()) {
                issues.push(ContractIssue::new(
                    "phase_task_duplicated",
                    format!("Phase {} lists task {task_id} twice.", phase.id),
                ));
                continue;
            }
            let Some(task) = tasks_by_id.get(task_id.as_str()) else {
                issues.push(ContractIssue::new(
                    "phase_task_unknown",
                    format!(
                        "Phase {} lists task {task_id}, which is not in this Contract.",
                        phase.id
                    ),
                ));
                continue;
            };
            if !claimed.insert(task_id.as_str()) {
                issues.push(
                    ContractIssue::new(
                        "phase_task_duplicated",
                        format!(
                            "Task {task_id} is claimed by more than one phase, so it could run in both."
                        ),
                    )
                    .task(&task.code),
                );
                continue;
            }
            if task.phase_id != phase.id {
                issues.push(
                    ContractIssue::new(
                        "phase_task_mismatch",
                        format!(
                            "Task {} is listed by phase {} but declares phase {}.",
                            task.code, phase.id, task.phase_id
                        ),
                    )
                    .task(&task.code),
                );
            }
        }
    }
    claimed
}

/// An acceptance criterion belongs to exactly one phase; returns criterion id -> phase id.
fn validate_phase_criteria<'a>(
    contract: &'a Contract,
    criteria: &OrderedIds<'_>,
    issues: &mut Vec<ContractIssue>,
) -> HashMap<&'a str, &'a str> {
    let mut owners = HashMap::new();
    for phase in &contract.phases {
        let mut seen = HashSet::new();
        for criterion_id in &phase.acceptance_ids {
            let id = criterion_id.as_str();
            if !seen.insert(id) {
                issues.push(ContractIssue::new(
                    "phase_criterion_duplicated",
                    format!("Phase {} lists acceptance criterion {id} twice.", phase.id),
                ));
                continue;
            }
            if !criteria.contains(id) {
                issues.push(ContractIssue::new(
                    "phase_criterion_unknown",
                    format!(
                        "Phase {} lists acceptance criterion {id}, which this Contract does not define.",
                        phase.id
                    ),
                ));
                continue;
            }
            if owners.contains_key(id) {
                issues.push(
                    ContractIssue::new(
                        "phase_criterion_duplicated",
                        format!("Acceptance criterion {id} is claimed by more than one phase."),
                    )
                    .criterion(id),
                );
                continue;
            }
            owners.insert(id, phase.id.as_str());
        }
    }
    owners
}

/// `validatePhasesAndTasks`.
pub(super) fn validate_phases_and_tasks(
    contract: &Contract,
    requirement_ids: &HashSet<&str>,
    criteria: &OrderedIds<'_>,
    issues: &mut Vec<ContractIssue>,
) {
    let phase_ids = validate_phases(contract, issues);
    let mut tasks_by_id: HashMap<&str, &Task> = HashMap::new();
    for task in &contract.tasks {
        if tasks_by_id.insert(task.id.as_str(), task).is_some() {
            issues.push(
                ContractIssue::new(
                    "task_id_duplicated",
                    format!("Task id {} is used by more than one task.", task.id),
                )
                .task(&task.code),
            );
        }
    }
    let claimed = validate_phase_tasks(contract, &tasks_by_id, issues);
    let criterion_phases = validate_phase_criteria(contract, criteria, issues);
    for task in contract
        .tasks
        .iter()
        .filter(|t| !claimed.contains(t.id.as_str()))
    {
        issues.push(
            ContractIssue::new(
                "task_phase_unlisted",
                format!("Task {} is not listed by any phase.", task.code),
            )
            .task(&task.code),
        );
    }
    for id in criteria
        .iter()
        .filter(|id| !criterion_phases.contains_key(id))
    {
        issues.push(
            ContractIssue::new(
                "criterion_phase_unlisted",
                format!(
                    "Acceptance criterion {id} belongs to no phase, so nothing would ever verify it."
                ),
            )
            .criterion(id),
        );
    }
    for task in &contract.tasks {
        validate_task_links(contract, task, &phase_ids, issues);
        validate_task_requirements(task, requirement_ids, issues);
        validate_task_criteria(task, criteria, &criterion_phases, issues);
    }
}

fn validate_task_links(
    contract: &Contract,
    task: &Task,
    phase_ids: &HashSet<&str>,
    issues: &mut Vec<ContractIssue>,
) {
    let code = &task.code;
    if task.contract_id != contract.id {
        issues.push(
            ContractIssue::new(
                "task_contract_mismatch",
                format!(
                    "Task {code} belongs to contract {}, not to this Contract.",
                    task.contract_id
                ),
            )
            .task(code),
        );
    }
    if !phase_ids.contains(task.phase_id.as_str()) {
        issues.push(
            ContractIssue::new(
                "task_phase_unknown",
                format!(
                    "Task {code} is in phase {}, which this Contract does not define.",
                    task.phase_id
                ),
            )
            .task(code),
        );
    }
}

fn validate_task_requirements(
    task: &Task,
    requirement_ids: &HashSet<&str>,
    issues: &mut Vec<ContractIssue>,
) {
    let code = &task.code;
    if task.requirement_ids.is_empty() {
        issues.push(
            ContractIssue::new(
                "task_requirement_empty",
                format!("Task {code} serves no requirement."),
            )
            .task(code),
        );
    }
    let mut seen = HashSet::new();
    for requirement_id in &task.requirement_ids {
        if !seen.insert(requirement_id.as_str()) {
            issues.push(
                ContractIssue::new(
                    "task_requirement_duplicated",
                    format!("Task {code} lists requirement {requirement_id} twice."),
                )
                .task(code)
                .requirement(requirement_id),
            );
            continue;
        }
        if !requirement_ids.contains(requirement_id.as_str()) {
            issues.push(
                ContractIssue::new(
                    "task_requirement_unknown",
                    format!(
                        "Task {code} serves requirement {requirement_id}, which this Contract does not define."
                    ),
                )
                .task(code)
                .requirement(requirement_id),
            );
        }
    }
}

fn validate_task_criteria(
    task: &Task,
    criteria: &OrderedIds<'_>,
    criterion_phases: &HashMap<&str, &str>,
    issues: &mut Vec<ContractIssue>,
) {
    let code = &task.code;
    let mut seen = HashSet::new();
    for criterion_id in &task.acceptance {
        let id = criterion_id.as_str();
        if !seen.insert(id) {
            issues.push(
                ContractIssue::new(
                    "task_criterion_duplicated",
                    format!("Task {code} lists acceptance criterion {id} twice."),
                )
                .task(code)
                .criterion(id),
            );
            continue;
        }
        if !criteria.contains(id) {
            issues.push(
                ContractIssue::new(
                    "task_criterion_unknown",
                    format!(
                        "Task {code} verifies acceptance criterion {id}, which this Contract does not define."
                    ),
                )
                .task(code)
                .criterion(id),
            );
            continue;
        }
        if criterion_phases
            .get(id)
            .is_some_and(|owner| *owner != task.phase_id)
        {
            issues.push(
                ContractIssue::new(
                    "task_criterion_phase_mismatch",
                    format!("Task {code} verifies criterion {id}, which belongs to another phase."),
                )
                .task(code)
                .criterion(id),
            );
        }
    }
}

// ── Workspace scopes ────────────────────────────────────────────────────

fn write_operation(operation: WriteScopeOperationsItem) -> &'static str {
    match operation {
        WriteScopeOperationsItem::Create => "create",
        WriteScopeOperationsItem::Modify => "modify",
    }
}

fn read_operation(operation: ReadScopeOperationsItem) -> &'static str {
    match operation {
        ReadScopeOperationsItem::Read => "read",
        ReadScopeOperationsItem::List => "list",
        ReadScopeOperationsItem::Search => "search",
    }
}

/// `validateTaskScopes`: the write scopes, then the read scopes, of every task.
pub(super) fn validate_task_scopes(contract: &Contract, issues: &mut Vec<ContractIssue>) {
    for task in &contract.tasks {
        let writes = task.write_scopes.iter().map(|scope| {
            let operations = scope.operations.iter().map(|o| write_operation(*o));
            (scope.path.as_str(), operations.collect())
        });
        validate_scopes(task, writes, "write_scope", issues);
        let reads = task.read_scopes.iter().map(|scope| {
            let operations = scope.operations.iter().map(|o| read_operation(*o));
            (scope.path.as_str(), operations.collect())
        });
        validate_scopes(task, reads, "read_scope", issues);
    }
}

fn validate_scopes<'a>(
    task: &Task,
    scopes: impl Iterator<Item = (&'a str, Vec<&'static str>)>,
    prefix: &str,
    issues: &mut Vec<ContractIssue>,
) {
    let code = &task.code;
    let mut paths = HashSet::new();
    for (path, operations) in scopes {
        if let Some(problem) = classify_workspace_path(path) {
            issues.push(
                ContractIssue::new(
                    format!("{prefix}_path_{}", problem.code()),
                    format!(
                        "Task {code} declares scope \"{path}\", which {}.",
                        problem.detail()
                    ),
                )
                .task(code),
            );
        } else if !paths.insert(path) {
            issues.push(
                ContractIssue::new(
                    format!("{prefix}_duplicated"),
                    format!("Task {code} declares scope {path} more than once."),
                )
                .task(code),
            );
        }
        if operations.is_empty() {
            issues.push(
                ContractIssue::new(
                    format!("{prefix}_operations_empty"),
                    format!("Task {code} declares scope \"{path}\" with no operation."),
                )
                .task(code),
            );
        }
        let mut seen = HashSet::new();
        for operation in operations {
            if !seen.insert(operation) {
                issues.push(
                    ContractIssue::new(
                        format!("{prefix}_operation_duplicated"),
                        format!(
                            "Task {code} declares operation {operation} twice on scope \"{path}\"."
                        ),
                    )
                    .task(code),
                );
            }
        }
    }
}
