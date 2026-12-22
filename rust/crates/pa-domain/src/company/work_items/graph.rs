//! Port of `core/src/workItemGraph.ts` (tests: `server/__tests__/workItemGraph.test.ts`, ported in
//! `graph_tests.rs`): the pure rules for work item priority, dependencies, and what a queued item
//! waits for. The server applies them when it saves or sends an item, and the board applies the
//! same checks before it asks, so both sides agree. No IO here.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use pa_protocol::messages::{WorkItemBlocker, WorkItemBlockerKind, WorkItemStatus};
use serde_json::Value;

use super::js::json_integer;

/// Priority of an item that names none: P2.
pub const WORK_ITEM_PRIORITY_DEFAULT: i64 = 2;
/// Most urgent priority (P0).
pub const WORK_ITEM_PRIORITY_MIN: i64 = 0;
/// Least urgent priority (P3).
pub const WORK_ITEM_PRIORITY_MAX: i64 = 3;
/// Most items one item may wait for.
pub const WORK_ITEM_DEPENDS_MAX: usize = 10;
/// Longest acceptance text, in characters.
pub const WORK_ITEM_ACCEPTANCE_MAX_CHARS: usize = 1000;

/// Why a dependency list is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependsOnRefusal {
    /// More than `WORK_ITEM_DEPENDS_MAX` waits.
    TooMany,
    /// One id listed twice.
    Duplicate,
    /// The item waits on itself.
    SelfWait,
    /// A wait names an id that is not on the board.
    Unknown,
    /// Saving the list would close a loop.
    Cycle,
}

impl DependsOnRefusal {
    /// The refusal as Node names it (`too_many`, `duplicate`, `self`, `unknown`, `cycle`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooMany => "too_many",
            Self::Duplicate => "duplicate",
            Self::SelfWait => "self",
            Self::Unknown => "unknown",
            Self::Cycle => "cycle",
        }
    }
}

/// What the queue needs to know about an item it may wait for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DependencyState {
    /// The item's status.
    pub status: WorkItemStatus,
    /// The item's #n.
    pub sequence: i64,
}

/// Whether a value is a priority the contract allows (a whole number 0–3).
#[must_use]
pub fn is_work_item_priority(value: &Value) -> bool {
    json_integer(value).is_some_and(|priority| {
        (WORK_ITEM_PRIORITY_MIN..=WORK_ITEM_PRIORITY_MAX).contains(&priority)
    })
}

/// The label the board shows for a priority, such as "P0".
#[must_use]
pub fn priority_label(priority: i64) -> String {
    format!("P{priority}")
}

/// Whether following `edges_of` from `nodes` ever returns to a node on the current path. Iterative,
/// so a long chain cannot overflow the stack, and each node is visited once.
pub fn graph_has_cycle<K: Eq + Hash + Clone>(
    nodes: &[K],
    mut edges_of: impl FnMut(&K) -> Vec<K>,
) -> bool {
    // false: open (on the current path); true: done.
    let mut state: HashMap<K, bool> = HashMap::new();
    for start in nodes {
        if state.contains_key(start) {
            continue;
        }
        let mut stack: Vec<(K, usize, Vec<K>)> = vec![(start.clone(), 0, edges_of(start))];
        state.insert(start.clone(), false);
        while let Some((node, next, edges)) = stack.last_mut() {
            let Some(target) = edges.get(*next).cloned() else {
                state.insert(node.clone(), true);
                stack.pop();
                continue;
            };
            *next += 1;
            match state.get(&target) {
                Some(false) => return true,
                Some(true) => continue,
                None => {}
            }
            state.insert(target.clone(), false);
            let target_edges = edges_of(&target);
            stack.push((target, 0, target_edges));
        }
    }
    false
}

/// Whether `self_id` is reachable from its own `depends_on` through stored dependencies, which means
/// saving `depends_on` for it would close a loop. `dependency_of` returns the stored dependencies of
/// an existing item, or `None` when no such item exists.
pub fn closes_loop<'a>(
    self_id: &str,
    depends_on: &[String],
    dependency_of: impl Fn(&str) -> Option<&'a [String]>,
) -> bool {
    let mut seen: HashSet<String> = HashSet::new();
    let mut pending: Vec<String> = depends_on.to_vec();
    while let Some(id) = pending.pop() {
        if id == self_id {
            return true;
        }
        if !seen.insert(id.clone()) {
            continue;
        }
        pending.extend(dependency_of(&id).unwrap_or_default().iter().cloned());
    }
    false
}

/// Checks a dependency list for one item before it is saved. `self_id` is `None` for an item that
/// does not exist yet, which cannot close a loop. Returns the first refusal, or `None`.
pub fn check_depends_on<'a>(
    self_id: Option<&str>,
    depends_on: &[String],
    dependency_of: impl Fn(&str) -> Option<&'a [String]>,
) -> Option<DependsOnRefusal> {
    if depends_on.len() > WORK_ITEM_DEPENDS_MAX {
        return Some(DependsOnRefusal::TooMany);
    }
    if depends_on.iter().collect::<HashSet<_>>().len() != depends_on.len() {
        return Some(DependsOnRefusal::Duplicate);
    }
    if self_id.is_some_and(|id| depends_on.iter().any(|dep| dep == id)) {
        return Some(DependsOnRefusal::SelfWait);
    }
    if depends_on.iter().any(|id| dependency_of(id).is_none()) {
        return Some(DependsOnRefusal::Unknown);
    }
    match self_id {
        Some(id) if closes_loop(id, depends_on, &dependency_of) => Some(DependsOnRefusal::Cycle),
        _ => None,
    }
}

/// Whether every item in `depends_on` is done. An empty list is trivially done.
pub fn dependencies_done(
    depends_on: &[String],
    state_of: impl Fn(&str) -> DependencyState,
) -> bool {
    depends_on
        .iter()
        .all(|id| state_of(id).status == WorkItemStatus::Done)
}

/// A blocker with only its kind set.
fn bare_blocker(kind: WorkItemBlockerKind) -> WorkItemBlocker {
    WorkItemBlocker {
        kind,
        sequence: None,
        area: None,
        running: None,
        limit: None,
        detail: None,
    }
}

/// Why a queued item is not sent yet, or `None` when nothing holds it. A failed dependency wins
/// over a pending one, and among several the lowest #n is named. `agent_busy` is true when another
/// item holds the same agent. The caller reports a removed dependency as failed with its old #n.
pub fn blocker_of(
    depends_on: &[String],
    state_of: impl Fn(&str) -> DependencyState,
    agent_busy: bool,
) -> Option<WorkItemBlocker> {
    let mut failed: Option<i64> = None;
    let mut pending: Option<i64> = None;
    for id in depends_on {
        let dependency = state_of(id);
        let slot = match dependency.status {
            WorkItemStatus::Failed => &mut failed,
            WorkItemStatus::Done => continue,
            _ => &mut pending,
        };
        if slot.is_none_or(|lowest| dependency.sequence < lowest) {
            *slot = Some(dependency.sequence);
        }
    }
    if let Some(sequence) = failed {
        return Some(WorkItemBlocker {
            sequence: Some(sequence),
            ..bare_blocker(WorkItemBlockerKind::Failed)
        });
    }
    if let Some(sequence) = pending {
        return Some(WorkItemBlocker {
            sequence: Some(sequence),
            ..bare_blocker(WorkItemBlockerKind::Dependency)
        });
    }
    agent_busy.then(|| bare_blocker(WorkItemBlockerKind::Agent))
}

/// Vietnamese sentence the board shows for a blocker. The server owns the wording.
#[must_use]
pub fn blocker_reason(blocker: &WorkItemBlocker) -> String {
    let sequence = blocker.sequence.unwrap_or(0);
    let area = blocker.area.as_deref().unwrap_or("");
    let running = blocker.running.unwrap_or(0);
    let limit = blocker.limit.unwrap_or(0);
    match blocker.kind {
        WorkItemBlockerKind::Agent => "Chờ agent rảnh để nhận việc.".to_owned(),
        WorkItemBlockerKind::Dependency => format!("Chờ việc #{sequence} xong."),
        WorkItemBlockerKind::Capacity => format!("Đầy chỗ ({running}/{limit}), chờ chỗ trống."),
        WorkItemBlockerKind::Area => format!("Chờ việc #{sequence} trả vùng {area}."),
        WorkItemBlockerKind::NoMember => "Chưa có agent rảnh trong repo này.".to_owned(),
        WorkItemBlockerKind::BusyCheckout => format!("Chờ agent khác rảnh, đang làm trong {area}."),
        WorkItemBlockerKind::PoolFull => {
            "Đã đủ phiên omp đang chạy, chờ chỗ trống rồi thử lại.".to_owned()
        }
        WorkItemBlockerKind::RepoFull => {
            format!("Repo {area} đang chạy {running}/{limit} việc, chờ có chỗ trống.")
        }
        WorkItemBlockerKind::Worktree => format!(
            "Chưa tạo được worktree riêng cho việc này: {}.",
            blocker.detail.as_deref().unwrap_or("lỗi không rõ")
        ),
        WorkItemBlockerKind::DiskFull => blocker.detail.clone().unwrap_or_else(|| {
            "Ổ đĩa trống chưa đủ để tạo worktree, việc vẫn đang chờ.".to_owned()
        }),
        WorkItemBlockerKind::Failed => format!("Việc #{sequence} bị lỗi, gỡ chờ hoặc giao lại."),
    }
}

/// Queue order for one agent, each side given as `(priority, sequence)`: higher priority (smaller
/// number) first, then creation order.
#[must_use]
pub fn compare_queue(a: (i64, i64), b: (i64, i64)) -> Ordering {
    a.0.cmp(&b.0).then(a.1.cmp(&b.1))
}

/// The prompt an agent receives: the text, then a blank line and "Xong khi: …" when the item has
/// acceptance. The acceptance is never part of the item's own text.
#[must_use]
pub fn compose_prompt(text: &str, acceptance: Option<&str>) -> String {
    match acceptance.map(super::js::js_trim) {
        Some(trimmed) if !trimmed.is_empty() => format!("{text}\n\nXong khi: {trimmed}"),
        _ => text.to_owned(),
    }
}
