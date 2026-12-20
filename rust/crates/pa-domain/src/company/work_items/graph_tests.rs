//! Ports `server/__tests__/workItemGraph.test.ts`.

use std::collections::HashMap;

use pa_protocol::messages::{WorkItemBlocker, WorkItemBlockerKind, WorkItemStatus};
use serde_json::json;

use super::graph::{
    DependencyState, DependsOnRefusal, WORK_ITEM_ACCEPTANCE_MAX_CHARS, WORK_ITEM_DEPENDS_MAX,
    blocker_of, blocker_reason, check_depends_on, closes_loop, compare_queue, compose_prompt,
    dependencies_done, graph_has_cycle, is_work_item_priority, priority_label,
};

fn graph(entries: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
    entries
        .iter()
        .map(|(id, waits)| {
            (
                (*id).to_owned(),
                waits.iter().map(|w| (*w).to_owned()).collect(),
            )
        })
        .collect()
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

fn at(status: WorkItemStatus, sequence: i64) -> DependencyState {
    DependencyState { status, sequence }
}

/// An id missing from the table reads as failed, like a removed item.
fn state_of(table: &[(&str, DependencyState)]) -> impl Fn(&str) -> DependencyState + use<> {
    let map: HashMap<String, DependencyState> = table
        .iter()
        .map(|(id, state)| ((*id).to_owned(), *state))
        .collect();
    move |id| {
        map.get(id)
            .copied()
            .unwrap_or(at(WorkItemStatus::Failed, 0))
    }
}

fn blocker(kind: WorkItemBlockerKind, sequence: Option<i64>) -> WorkItemBlocker {
    WorkItemBlocker {
        kind,
        sequence,
        area: None,
        running: None,
        limit: None,
        detail: None,
    }
}

// workItemGraph.test.ts > priority values > accepts whole numbers from P0 to P3 only
#[test]
fn priority_values_accept_whole_numbers_from_p0_to_p3_only() {
    for value in [json!(0), json!(1), json!(2), json!(3), json!(2.0)] {
        assert!(is_work_item_priority(&value));
    }
    for value in [json!(-1), json!(4), json!(2.5), json!("2"), json!(null)] {
        assert!(!is_work_item_priority(&value));
    }
}

// workItemGraph.test.ts > priority values > labels a priority as P followed by its number
#[test]
fn priority_values_label_a_priority_as_p_and_its_number() {
    assert_eq!(priority_label(0), "P0");
    assert_eq!(priority_label(3), "P3");
}

// workItemGraph.test.ts > checkDependsOn > accepts a wait list at the cap and refuses one more
#[test]
fn check_depends_on_accepts_the_cap_and_refuses_one_more() {
    let no_waits = |_: &str| Some(&[][..]);
    let mut at_cap: Vec<String> = (0..WORK_ITEM_DEPENDS_MAX)
        .map(|i| format!("id-{i}"))
        .collect();
    assert_eq!(check_depends_on(Some("self"), &at_cap, no_waits), None);
    at_cap.push("id-extra".to_owned());
    assert_eq!(
        check_depends_on(Some("self"), &at_cap, no_waits),
        Some(DependsOnRefusal::TooMany)
    );
}

// workItemGraph.test.ts > checkDependsOn > refuses a repeated wait
#[test]
fn check_depends_on_refuses_a_repeated_wait() {
    let no_waits = |_: &str| Some(&[][..]);
    assert_eq!(
        check_depends_on(Some("self"), &ids(&["a", "b", "a"]), no_waits),
        Some(DependsOnRefusal::Duplicate)
    );
}

// workItemGraph.test.ts > checkDependsOn > refuses a wait on itself only for an item that already exists
#[test]
fn check_depends_on_refuses_self_only_for_an_existing_item() {
    let no_waits = |_: &str| Some(&[][..]);
    assert_eq!(
        check_depends_on(Some("a"), &ids(&["a"]), no_waits),
        Some(DependsOnRefusal::SelfWait)
    );
    assert_eq!(check_depends_on(None, &ids(&["a"]), no_waits), None);
}

// workItemGraph.test.ts > checkDependsOn > refuses a wait on an id that is not on the board
#[test]
fn check_depends_on_refuses_an_unknown_id() {
    assert_eq!(
        check_depends_on(Some("a"), &ids(&["gone"]), |_| None),
        Some(DependsOnRefusal::Unknown)
    );
}

// workItemGraph.test.ts > checkDependsOn > refuses a wait that closes a loop, and accepts a diamond
#[test]
fn check_depends_on_refuses_a_loop_and_accepts_a_diamond() {
    let looped = graph(&[("b", &["a"])]);
    assert_eq!(
        check_depends_on(Some("a"), &ids(&["b"]), |id| looped
            .get(id)
            .map(Vec::as_slice)),
        Some(DependsOnRefusal::Cycle)
    );
    let diamond = graph(&[("b", &["d"]), ("c", &["d"]), ("d", &[])]);
    assert_eq!(
        check_depends_on(Some("a"), &ids(&["b", "c"]), |id| diamond
            .get(id)
            .map(Vec::as_slice)),
        None
    );
}

// workItemGraph.test.ts > checkDependsOn > reports the first refusal in order: too many before unknown
#[test]
fn check_depends_on_reports_too_many_before_unknown() {
    let unknown: Vec<String> = (0..=WORK_ITEM_DEPENDS_MAX)
        .map(|i| format!("x{i}"))
        .collect();
    assert_eq!(
        check_depends_on(Some("a"), &unknown, |_| None),
        Some(DependsOnRefusal::TooMany)
    );
}

// workItemGraph.test.ts > closesLoop and graphHasCycle > finds a loop back to the item itself, and ignores a loop elsewhere
#[test]
fn closes_loop_finds_a_loop_to_itself_and_ignores_one_elsewhere() {
    let back = graph(&[("b", &["c"]), ("c", &["a"])]);
    assert!(closes_loop("a", &ids(&["b"]), |id| back
        .get(id)
        .map(Vec::as_slice)));
    let elsewhere = graph(&[("b", &["c"]), ("c", &["b"])]);
    assert!(!closes_loop("a", &ids(&["b"]), |id| elsewhere
        .get(id)
        .map(Vec::as_slice)));
}

// workItemGraph.test.ts > closesLoop and graphHasCycle > detects a self loop and a loop of three
#[test]
fn graph_has_cycle_detects_a_self_loop_and_a_loop_of_three() {
    let own = graph(&[("a", &["a"])]);
    assert!(graph_has_cycle(&ids(&["a"]), |n| own
        .get(n)
        .cloned()
        .unwrap_or_default()));
    let three = graph(&[("a", &["b"]), ("b", &["c"]), ("c", &["a"])]);
    assert!(graph_has_cycle(&ids(&["a", "b", "c"]), |n| three
        .get(n)
        .cloned()
        .unwrap_or_default()));
}

// workItemGraph.test.ts > closesLoop and graphHasCycle > accepts an acyclic graph, including a long chain without recursion
#[test]
fn graph_has_cycle_accepts_an_acyclic_graph_and_a_long_chain() {
    let acyclic = graph(&[("a", &["b", "c"]), ("b", &["c"]), ("c", &[])]);
    assert!(!graph_has_cycle(&ids(&["a"]), |n| acyclic
        .get(n)
        .cloned()
        .unwrap_or_default()));
    let nodes: Vec<usize> = (0..50_000).collect();
    let len = nodes.len();
    assert!(!graph_has_cycle(&nodes, |i| if i + 1 < len {
        vec![i + 1]
    } else {
        vec![]
    }));
}

// workItemGraph.test.ts > blockerOf > returns no blocker when every wait is done and the agent is free
#[test]
fn blocker_of_returns_none_when_waits_are_done_and_the_agent_is_free() {
    assert_eq!(blocker_of(&[], state_of(&[]), false), None);
    let done = state_of(&[("a", at(WorkItemStatus::Done, 1))]);
    assert_eq!(blocker_of(&ids(&["a"]), done, false), None);
}

// workItemGraph.test.ts > blockerOf > treats a wait in review as not done yet
#[test]
fn blocker_of_treats_review_as_not_done() {
    let review = state_of(&[("a", at(WorkItemStatus::Review, 2))]);
    assert_eq!(
        blocker_of(&ids(&["a"]), review, false),
        Some(blocker(WorkItemBlockerKind::Dependency, Some(2)))
    );
}

// workItemGraph.test.ts > blockerOf > names the lowest pending #n
#[test]
fn blocker_of_names_the_lowest_pending_sequence() {
    let table = state_of(&[
        ("a", at(WorkItemStatus::Running, 5)),
        ("b", at(WorkItemStatus::Queued, 3)),
    ]);
    assert_eq!(
        blocker_of(&ids(&["a", "b"]), table, false),
        Some(blocker(WorkItemBlockerKind::Dependency, Some(3)))
    );
}

// workItemGraph.test.ts > blockerOf > prefers a failed wait over a pending one, and names the lowest failed #n
#[test]
fn blocker_of_prefers_the_lowest_failed_wait() {
    let table = state_of(&[
        ("a", at(WorkItemStatus::Queued, 1)),
        ("b", at(WorkItemStatus::Failed, 7)),
        ("c", at(WorkItemStatus::Failed, 4)),
    ]);
    assert_eq!(
        blocker_of(&ids(&["a", "b", "c"]), table, false),
        Some(blocker(WorkItemBlockerKind::Failed, Some(4)))
    );
}

// workItemGraph.test.ts > blockerOf > holds the item for its agent only when nothing it waits for holds it
#[test]
fn blocker_of_holds_for_the_agent_only_when_no_wait_holds_it() {
    assert_eq!(
        blocker_of(&[], state_of(&[]), true),
        Some(blocker(WorkItemBlockerKind::Agent, None))
    );
    let queued = state_of(&[("a", at(WorkItemStatus::Queued, 1))]);
    assert_eq!(
        blocker_of(&ids(&["a"]), queued, true),
        Some(blocker(WorkItemBlockerKind::Dependency, Some(1)))
    );
}

// workItemGraph.test.ts > blockerReason > states each blocker in Vietnamese with its #n
#[test]
fn blocker_reason_states_each_blocker_in_vietnamese() {
    assert_eq!(
        blocker_reason(&blocker(WorkItemBlockerKind::Agent, None)),
        "Chờ agent rảnh để nhận việc."
    );
    assert_eq!(
        blocker_reason(&blocker(WorkItemBlockerKind::Dependency, Some(3))),
        "Chờ việc #3 xong."
    );
    assert_eq!(
        blocker_reason(&blocker(WorkItemBlockerKind::Failed, Some(4))),
        "Việc #4 bị lỗi, gỡ chờ hoặc giao lại."
    );
}

// Extra (no Node test): the other blocker kinds word their fields as Node does.
#[test]
fn blocker_reason_words_the_capacity_area_and_disk_blockers() {
    let mut capacity = blocker(WorkItemBlockerKind::Capacity, None);
    capacity.running = Some(4);
    capacity.limit = Some(4);
    assert_eq!(blocker_reason(&capacity), "Đầy chỗ (4/4), chờ chỗ trống.");
    let mut worktree = blocker(WorkItemBlockerKind::Worktree, None);
    assert_eq!(
        blocker_reason(&worktree),
        "Chưa tạo được worktree riêng cho việc này: lỗi không rõ."
    );
    worktree.detail = Some("hết chỗ".to_owned());
    assert_eq!(
        blocker_reason(&worktree),
        "Chưa tạo được worktree riêng cho việc này: hết chỗ."
    );
    assert_eq!(
        blocker_reason(&blocker(WorkItemBlockerKind::DiskFull, None)),
        "Ổ đĩa trống chưa đủ để tạo worktree, việc vẫn đang chờ."
    );
}

// workItemGraph.test.ts > dependenciesDone > treats an empty wait list as done, and a review as not done
#[test]
fn dependencies_done_treats_empty_as_done_and_review_as_not_done() {
    assert!(dependencies_done(&[], state_of(&[])));
    let table = state_of(&[
        ("a", at(WorkItemStatus::Done, 1)),
        ("b", at(WorkItemStatus::Review, 2)),
    ]);
    assert!(!dependencies_done(&ids(&["a", "b"]), table));
}

// workItemGraph.test.ts > compareQueue > orders by priority first, then by creation, never by anything else
#[test]
fn compare_queue_orders_by_priority_then_creation() {
    let mut items = vec![(2, 1), (0, 9), (2, 0), (1, 5), (0, 4)];
    items.sort_by(|a, b| compare_queue(*a, *b));
    assert_eq!(items, vec![(0, 4), (0, 9), (1, 5), (2, 0), (2, 1)]);
}

// workItemGraph.test.ts > composePrompt > sends the text alone when there are no criteria or only blank ones
#[test]
fn compose_prompt_sends_the_text_alone_without_criteria() {
    assert_eq!(compose_prompt("Sửa", None), "Sửa");
    assert_eq!(compose_prompt("Sửa", Some("  \n ")), "Sửa");
}

// workItemGraph.test.ts > composePrompt > adds the criteria after a blank line, trimmed
#[test]
fn compose_prompt_adds_the_trimmed_criteria_after_a_blank_line() {
    assert_eq!(
        compose_prompt("Sửa", Some("  Test pass  ")),
        "Sửa\n\nXong khi: Test pass"
    );
}

// workItemGraph.test.ts > composePrompt > keeps the criteria length limit as a whole number of characters
#[test]
fn compose_prompt_keeps_the_criteria_limit() {
    assert_eq!(WORK_ITEM_ACCEPTANCE_MAX_CHARS, 1000);
}
