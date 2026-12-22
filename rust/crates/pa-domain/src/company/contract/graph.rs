//! `validateContract` and `detectDependencyCycles` of `companyWorkflow.ts`.

use std::collections::{HashMap, HashSet};

use pa_protocol::messages::{Contract, Task};

use super::{ContractIssue, ContractValidation};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Visiting,
    Done,
}

/// `detectDependencyCycles`: codes of the tasks that sit on a dependency cycle, in task order.
///
/// An iterative colouring DFS marks everything between a back edge and its target, so a loop is
/// reported once per member. Unknown dependencies are skipped (`validate_contract` reports them).
#[must_use]
pub fn detect_dependency_cycles(tasks: &[Task]) -> Vec<String> {
    // Collecting keeps the last task of a duplicated id, like a JS Map built the same way.
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut state: HashMap<&str, Mark> = HashMap::new();
    let mut in_cycle: HashSet<&str> = HashSet::new();
    for root in tasks {
        if state.contains_key(root.id.as_str()) {
            continue;
        }
        let mut stack: Vec<(&str, usize)> = vec![(root.id.as_str(), 0)];
        state.insert(root.id.as_str(), Mark::Visiting);
        while let Some(&(id, index)) = stack.last() {
            let dependency = by_id
                .get(id)
                .copied()
                .and_then(|task| task.depends_on.get(index));
            let Some(dependency) = dependency.map(String::as_str) else {
                state.insert(id, Mark::Done);
                stack.pop();
                continue;
            };
            if let Some(top) = stack.last_mut() {
                top.1 += 1;
            }
            if !by_id.contains_key(dependency) {
                continue;
            }
            match state.get(dependency) {
                Some(Mark::Visiting) => {
                    let start = stack.iter().position(|(entry, _)| *entry == dependency);
                    in_cycle.extend(stack[start.unwrap_or(0)..].iter().map(|(entry, _)| *entry));
                }
                Some(Mark::Done) => {}
                None => {
                    state.insert(dependency, Mark::Visiting);
                    stack.push((dependency, 0));
                }
            }
        }
    }
    tasks
        .iter()
        .filter(|t| in_cycle.contains(t.id.as_str()))
        .map(|t| t.code.clone())
        .collect()
}

/// `validateContract`: is this Contract schedulable at all? (duplicate task codes, empty
/// acceptance, unknown dependencies, cycles, criteria mapping to no requirement, requirements no
/// task plans). Messages are Node's Vietnamese text.
#[must_use]
pub fn validate_contract(contract: &Contract) -> ContractValidation {
    let mut issues = Vec::new();
    let tasks = &contract.tasks;
    let mut codes = HashSet::new();
    for task in tasks {
        if !codes.insert(task.code.as_str()) {
            issues.push(
                ContractIssue::new(
                    "task_code_duplicated",
                    format!("Mã nhiệm vụ {} xuất hiện nhiều lần hơn một.", task.code),
                )
                .task(&task.code),
            );
        }
    }
    let ids: HashSet<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    for task in tasks {
        if task.acceptance.is_empty() {
            issues.push(
                ContractIssue::new(
                    "task_acceptance_empty",
                    format!("Nhiệm vụ {} không có tiêu chí nghiệm thu nào.", task.code),
                )
                .task(&task.code),
            );
        }
        for _ in task.depends_on.iter().filter(|d| !ids.contains(d.as_str())) {
            issues.push(
                ContractIssue::new(
                    "task_dependency_unknown",
                    format!(
                        "Nhiệm vụ {} phụ thuộc vào một nhiệm vụ không có trong hợp đồng.",
                        task.code
                    ),
                )
                .task(&task.code),
            );
        }
    }
    for code in detect_dependency_cycles(tasks) {
        issues.push(
            ContractIssue::new(
                "contract_dependency_cycle",
                format!("Nhiệm vụ {code} tham gia một vòng lặp phụ thuộc."),
            )
            .task(&code),
        );
    }
    for criterion in contract
        .acceptance
        .iter()
        .filter(|c| c.requirement_ids.is_empty())
    {
        issues.push(
            ContractIssue::new(
                "criterion_without_requirement",
                "Một tiêu chí nghiệm thu không ánh xạ tới yêu cầu nào.",
            )
            .criterion(&criterion.id),
        );
    }
    // An uncovered requirement is the "the agent quietly dropped a third of the request" failure.
    let tasked: HashSet<&str> = tasks
        .iter()
        .flat_map(|t| t.requirement_ids.iter().map(String::as_str))
        .collect();
    for requirement in contract
        .requirements
        .iter()
        .filter(|r| !tasked.contains(r.id.as_str()))
    {
        issues.push(
            ContractIssue::new(
                "requirement_without_task",
                format!(
                    "Yêu cầu \"{}\" chưa có nhiệm vụ nào được lên kế hoạch cho nó.",
                    requirement.text
                ),
            )
            .requirement(&requirement.id),
        );
    }
    ContractValidation::from_issues(issues)
}
