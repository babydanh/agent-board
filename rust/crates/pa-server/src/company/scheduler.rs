//! `scheduler.ts` + `workspaceLocks.ts`: which task of an approved Contract runs now, and what it
//! must own first. A task is dispatched only with its write scopes and shared resources locked AND
//! its worker, model-call and live-runner leases granted; a lease refused after the lock was taken
//! gives the lock back. Order is phase ordinal, then creation order.
//!
//! Locks: identity is the canonical path (`resolveWorkspaceTarget`), folded for case on Windows; a
//! directory contains everything under it; a scope that cannot be placed locks the whole
//! workspace; shared resources serialize whoever names them. Acquisition is all or nothing.
//!
//! Scope: one [`Scheduler`] per open folder (held by its runs); nothing per socket.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use pa_domain::company::policy::resolve_workspace_target;
use pa_domain::company::pool::{COMPANY_MAX_LIVE_RUNNERS, session_holds_runner};
use pa_protocol::messages::{CompanySession, Contract, Task, WriteScope, WriteScopeKind};

use crate::company::coordinator as co;
use crate::company::os_fs::OsFs;

/// `COMPANY_MAX_WORKERS` and `COMPANY_MAX_MODEL_CALLS`.
pub const MAX_WORKERS: usize = 4;
/// `COMPANY_MAX_MODEL_CALLS`.
pub const MAX_MODEL_CALLS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
struct LockScope {
    key: String,
    directory: bool,
    declared: String,
    workspace_wide: bool,
}

/// One refused lock (`LockConflict`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockConflict {
    /// A resource rather than a scope.
    pub resource: bool,
    /// The path or resource the Contract declared.
    pub declared: String,
    /// Who holds it.
    pub owners: Vec<String>,
}

/// `WorkspaceLockTable`.
pub struct LockTable {
    root: PathBuf,
    fold_case: bool,
    /// key -> (owner, directory) for scopes, key -> owner for resources.
    scopes: HashMap<String, (HashSet<String>, bool)>,
    resources: HashMap<String, String>,
}

impl LockTable {
    /// A table for one workspace root (absolute).
    #[must_use]
    pub fn new(root: &Path, fold_case: bool) -> Self {
        Self {
            root: root.to_path_buf(),
            fold_case,
            scopes: HashMap::new(),
            resources: HashMap::new(),
        }
    }

    fn fold(&self, value: &str) -> String {
        let normalized = value.replace('\\', "/");
        if self.fold_case {
            normalized.to_lowercase()
        } else {
            normalized
        }
    }

    /// `resolveScope`: the canonical key, or the whole workspace when it cannot be placed.
    fn resolve(&self, scope: &WriteScope) -> LockScope {
        match resolve_workspace_target(&OsFs, &self.root, &scope.path) {
            Some(canonical) => LockScope {
                key: self.fold(&canonical.to_string_lossy()),
                directory: scope.kind == WriteScopeKind::Directory,
                declared: scope.path.clone(),
                workspace_wide: false,
            },
            None => LockScope {
                key: self.fold(&self.root.to_string_lossy()),
                directory: true,
                declared: scope.path.clone(),
                workspace_wide: true,
            },
        }
    }

    /// `overlappingOwners`: holders of a different lock that overlaps the scope.
    fn overlapping(&self, scope: &LockScope, requester: &str) -> Vec<String> {
        let mut owners = BTreeSet::new();
        for (key, (held, directory)) in &self.scopes {
            let same = *key == scope.key;
            let nested = (scope.directory || *directory)
                && (key.starts_with(&format!("{}/", scope.key))
                    || scope.key.starts_with(&format!("{key}/")));
            if same || nested {
                owners.extend(held.iter().filter(|o| *o != requester).cloned());
            }
        }
        owners.into_iter().collect()
    }

    /// `acquire`: every scope and resource, or nothing; Ok(true) when a scope locked the whole
    /// workspace.
    ///
    /// # Errors
    /// The conflicts, in the order the request named them.
    pub fn acquire(
        &mut self,
        owner: &str,
        scopes: &[WriteScope],
        resources: &[String],
    ) -> Result<bool, Vec<LockConflict>> {
        let mut resolved: Vec<LockScope> = Vec::new();
        for scope in scopes.iter().map(|s| self.resolve(s)) {
            if !resolved.iter().any(|r| r.key == scope.key) {
                resolved.push(scope);
            }
        }
        let mut keys: Vec<String> = Vec::new();
        for key in resources.iter().map(|r| self.fold(r)) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        let mut conflicts = Vec::new();
        for scope in &resolved {
            let owners = self.overlapping(scope, owner);
            if !owners.is_empty() {
                conflicts.push(LockConflict {
                    resource: false,
                    declared: scope.declared.clone(),
                    owners,
                });
            }
        }
        for key in &keys {
            if let Some(holder) = self.resources.get(key).filter(|h| *h != owner) {
                conflicts.push(LockConflict {
                    resource: true,
                    declared: key.clone(),
                    owners: vec![holder.clone()],
                });
            }
        }
        if !conflicts.is_empty() {
            return Err(conflicts);
        }
        for scope in &resolved {
            let entry = self
                .scopes
                .entry(scope.key.clone())
                .or_insert_with(|| (HashSet::new(), scope.directory));
            entry.0.insert(owner.to_owned());
        }
        for key in keys {
            self.resources.insert(key, owner.to_owned());
        }
        Ok(resolved.iter().any(|s| s.workspace_wide))
    }

    /// `release`: every key the owner holds.
    pub fn release(&mut self, owner: &str) {
        self.resources.retain(|_, holder| holder != owner);
        self.scopes.retain(|_, (owners, _)| {
            owners.remove(owner);
            !owners.is_empty()
        });
    }
}

/// Units one dispatched task holds (`CapacityGrant`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Grant {
    /// Workers.
    pub workers: usize,
    /// Model calls.
    pub model_calls: usize,
    /// Live runners.
    pub live_runners: usize,
}

/// Why a task waits (`DispatchHoldReason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// `contract_not_approved`.
    ContractNotApproved,
    /// `status_not_runnable`.
    StatusNotRunnable,
    /// `already_dispatched`.
    AlreadyDispatched,
    /// `dependency_not_done`.
    DependencyNotDone,
    /// `dependency_unknown`.
    DependencyUnknown,
    /// `dependency_cycle`.
    DependencyCycle,
    /// `session_busy`.
    SessionBusy,
    /// `scope_conflict`.
    ScopeConflict,
    /// `resource_conflict`.
    ResourceConflict,
    /// `worker_limit`.
    WorkerLimit,
    /// `model_call_limit`.
    ModelCallLimit,
    /// `live_runner_limit`.
    LiveRunnerLimit,
}

/// A task that waits, and why (`HeldDispatch`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// Task id.
    pub task_id: String,
    /// The reason.
    pub reason: Hold,
    /// The sentence Node reports.
    pub detail: String,
}

/// `DispatchPlan` (the dispatched ids, in order, and what waits).
#[derive(Debug, Default)]
pub struct Plan {
    /// Tasks to start now, each holding its locks and leases.
    pub dispatch: Vec<String>,
    /// Tasks that wait.
    pub waiting: Vec<Held>,
}

/// `RUNNABLE_STATUSES`.
const RUNNABLE: [&str; 3] = ["planned", "ready", "changes_requested"];
/// `BUSY_SESSION_STATUSES`.
const BUSY: [&str; 5] = ["starting", "busy", "waiting_input", "pausing", "stopping"];

/// `cycleCodes`: codes of tasks on, or upstream of, a dependency cycle.
fn cycle_codes(tasks: &[Task]) -> HashSet<String> {
    fn visit<'a>(
        task: &'a Task,
        by_id: &HashMap<&str, &'a Task>,
        state: &mut HashMap<&'a str, bool>,
        cyclic: &mut HashSet<String>,
    ) {
        match state.get(task.id.as_str()) {
            Some(true) => return,
            Some(false) => {
                cyclic.insert(task.code.clone());
                return;
            }
            None => {}
        }
        state.insert(task.id.as_str(), false);
        for dependency in task
            .depends_on
            .iter()
            .filter_map(|id| by_id.get(id.as_str()))
        {
            let before = cyclic.len();
            visit(dependency, by_id, state, cyclic);
            if cyclic.len() != before && cyclic.contains(&dependency.code) {
                cyclic.insert(task.code.clone());
            }
        }
        state.insert(task.id.as_str(), true);
    }
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let (mut state, mut cyclic) = (HashMap::new(), HashSet::new());
    for task in tasks {
        visit(task, &by_id, &mut state, &mut cyclic);
    }
    cyclic
}

/// `Scheduler`.
pub struct Scheduler {
    locks: LockTable,
    grants: BTreeMap<String, Grant>,
    dispatched: HashSet<String>,
    external_runners: usize,
}

impl Scheduler {
    /// A scheduler for one workspace root.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            locks: LockTable::new(root, cfg!(windows)),
            grants: BTreeMap::new(),
            dispatched: HashSet::new(),
            external_runners: 0,
        }
    }

    /// `capacitySnapshot`: units in use (runners include the sessions holding one).
    #[must_use]
    pub fn in_use(&self) -> Grant {
        self.grants.values().fold(
            Grant {
                live_runners: self.external_runners,
                ..Grant::default()
            },
            |sum, g| Grant {
                workers: sum.workers + g.workers,
                model_calls: sum.model_calls + g.model_calls,
                live_runners: sum.live_runners + g.live_runners,
            },
        )
    }

    /// `tryAcquire`: all or nothing, naming the pool that ran out.
    fn try_acquire(&mut self, owner: &str, want: Grant) -> Result<(), Hold> {
        let used = self.in_use();
        if used.workers + want.workers > MAX_WORKERS {
            return Err(Hold::WorkerLimit);
        }
        if used.model_calls + want.model_calls > MAX_MODEL_CALLS {
            return Err(Hold::ModelCallLimit);
        }
        if used.live_runners + want.live_runners > COMPANY_MAX_LIVE_RUNNERS {
            return Err(Hold::LiveRunnerLimit);
        }
        self.grants.insert(owner.to_owned(), want);
        Ok(())
    }

    /// `release`: a finished task's lock and leases.
    pub fn release(&mut self, task_id: &str) {
        self.dispatched.remove(task_id);
        self.locks.release(task_id);
        self.grants.remove(task_id);
    }

    /// `holdReason`.
    fn hold(
        &self,
        task: &Task,
        by_id: &HashMap<&str, &Task>,
        cyclic: &HashSet<String>,
        done: &HashSet<&str>,
        sessions: &[CompanySession],
    ) -> Option<(Hold, String)> {
        let status = co::wire(&task.status);
        let code = &task.code;
        if !RUNNABLE.contains(&status.as_str()) {
            return Some((Hold::StatusNotRunnable, format!("{code} is {status}.")));
        }
        if self.dispatched.contains(&task.id) {
            return Some((
                Hold::AlreadyDispatched,
                format!("{code} already holds its lock and leases."),
            ));
        }
        if cyclic.contains(code) {
            return Some((
                Hold::DependencyCycle,
                format!("{code} sits on a dependency cycle."),
            ));
        }
        let unknown = task
            .depends_on
            .iter()
            .filter(|d| !by_id.contains_key(d.as_str()))
            .count();
        if unknown > 0 {
            return Some((
                Hold::DependencyUnknown,
                format!("{code} depends on {unknown} task(s) that are not in this Contract."),
            ));
        }
        let unfinished = task
            .depends_on
            .iter()
            .filter(|d| !done.contains(d.as_str()))
            .count();
        if unfinished > 0 {
            return Some((
                Hold::DependencyNotDone,
                format!("{code} waits on {unfinished} unfinished task(s)."),
            ));
        }
        let session = task
            .session_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .and_then(|id| sessions.iter().find(|s| s.id == id));
        if let Some(session) = session {
            let status = co::wire(&session.status);
            if BUSY.contains(&status.as_str()) {
                return Some((
                    Hold::SessionBusy,
                    format!("{code} is assigned to {}, which is {status}.", session.code),
                ));
            }
        }
        None
    }

    /// `plan`: each candidate in phase-then-creation order is dispatched with both its lock and
    /// its leases, or reported waiting with the exact reason.
    pub fn plan(&mut self, contract: &Contract, sessions: &[CompanySession]) -> Plan {
        let mut plan = Plan::default();
        let ordinals: HashMap<&str, i64> = contract
            .phases
            .iter()
            .map(|p| (p.id.as_str(), p.ordinal))
            .collect();
        let mut ordered: Vec<(usize, &Task)> = contract.tasks.iter().enumerate().collect();
        ordered.sort_by_key(|(index, task)| {
            (
                ordinals
                    .get(task.phase_id.as_str())
                    .copied()
                    .unwrap_or(i64::MAX),
                *index,
            )
        });
        self.external_runners = sessions.iter().filter(|s| session_holds_runner(s)).count();
        let status = co::wire(&contract.status);
        if status != "approved" && status != "running" {
            plan.waiting = ordered
                .iter()
                .map(|(_, task)| Held {
                    task_id: task.id.clone(),
                    reason: Hold::ContractNotApproved,
                    detail: format!(
                        "Contract {} is {status}; work starts only after approval.",
                        contract.code
                    ),
                })
                .collect();
            return plan;
        }
        let by_id: HashMap<&str, &Task> =
            contract.tasks.iter().map(|t| (t.id.as_str(), t)).collect();
        let cyclic = cycle_codes(&contract.tasks);
        let done: HashSet<&str> = contract
            .tasks
            .iter()
            .filter(|t| co::wire(&t.status) == "done")
            .map(|t| t.id.as_str())
            .collect();
        for (_, task) in ordered {
            let held = |reason: Hold, detail: String| Held {
                task_id: task.id.clone(),
                reason,
                detail,
            };
            if let Some((reason, detail)) = self.hold(task, &by_id, &cyclic, &done, sessions) {
                plan.waiting.push(held(reason, detail));
                continue;
            }
            if let Err(conflicts) =
                self.locks
                    .acquire(&task.id, &task.write_scopes, &task.shared_resources)
            {
                let first = &conflicts[0];
                let holders: Vec<&str> = first
                    .owners
                    .iter()
                    .map(|o| {
                        by_id
                            .get(o.as_str())
                            .map_or(o.as_str(), |t| t.code.as_str())
                    })
                    .collect();
                let reason = if first.resource {
                    Hold::ResourceConflict
                } else {
                    Hold::ScopeConflict
                };
                plan.waiting.push(held(
                    reason,
                    format!("{} is held by {}.", first.declared, holders.join(", ")),
                ));
                continue;
            }
            let session_mode = co::wire(&task.execution_mode) == "session";
            let want = Grant {
                workers: 1,
                model_calls: 1,
                live_runners: usize::from(session_mode),
            };
            if let Err(reason) = self.try_acquire(&task.id, want) {
                self.locks.release(&task.id);
                let pool = match reason {
                    Hold::WorkerLimit => "workers",
                    Hold::ModelCallLimit => "modelCalls",
                    _ => "liveRunners",
                };
                plan.waiting
                    .push(held(reason, format!("No {pool} capacity left.")));
                continue;
            }
            self.dispatched.insert(task.id.clone());
            plan.dispatch.push(task.id.clone());
        }
        plan
    }
}

#[cfg(test)]
mod tests {
    use pa_protocol::messages::{CompanySession, Contract};
    use serde_json::{Value, json};

    use super::{Hold, Scheduler};

    fn task(id: &str, phase: &str, depends: &[&str], scope: &str, status: &str) -> Value {
        json!({
            "id": id, "code": format!("PA-{id}"), "contractId": "c1", "phaseId": phase, "title": id,
            "requirementIds": [], "dependsOn": depends, "workstreamId": "ws",
            "readScopes": [], "writeScopes": [ { "path": scope, "kind": "directory", "operations": ["modify"] } ],
            "sharedResources": [], "acceptance": [], "executionMode": "session", "status": status,
            "attemptIds": [], "routeReason": "",
        })
    }

    fn contract(status: &str, tasks: &[Value]) -> Contract {
        serde_json::from_value(json!({
            "id": "c1", "code": "PA-C0001", "revision": 1, "promptIds": [], "requirements": [],
            "phases": [ { "id": "p2", "title": "B", "ordinal": 2, "taskIds": [], "acceptanceIds": [] },
                        { "id": "p1", "title": "A", "ordinal": 1, "taskIds": [], "acceptanceIds": [] } ],
            "tasks": tasks, "assumptions": [], "decisions": [], "acceptance": [], "status": status,
        }))
        .expect("contract")
    }

    fn root() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("pa-sched-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).expect("root");
        std::fs::canonicalize(&root).expect("canonical")
    }

    fn reasons(plan: &super::Plan) -> Vec<(String, Hold)> {
        plan.waiting
            .iter()
            .map(|h| (h.task_id.clone(), h.reason))
            .collect()
    }

    // TC-SCHED-01 (scheduler.ts plan): nothing runs before approval; then phase order, dependencies,
    // overlapping scopes and the four workers decide what starts; a release frees the slot.
    #[test]
    fn the_scheduler_dispatches_in_phase_order_within_locks_and_leases() {
        let mut scheduler = Scheduler::new(&root());
        let tasks = [
            task("t1", "p2", &[], "docs", "planned"),
            task("t2", "p1", &[], "src", "ready"),
            task("t3", "p1", &[], "src/a", "ready"),
            task("t4", "p2", &["t2"], "lib", "planned"),
            task("t5", "p2", &[], "x", "running"),
            task("t6", "p2", &[], "y", "planned"),
            task("t7", "p2", &[], "z", "planned"),
            task("t8", "p2", &[], "w", "planned"),
        ];
        let sessions: Vec<CompanySession> = Vec::new();
        let draft = scheduler.plan(&contract("awaiting_approval", &tasks), &sessions);
        assert_eq!(draft.dispatch, Vec::<String>::new());
        assert!(
            reasons(&draft)
                .iter()
                .all(|(_, r)| *r == Hold::ContractNotApproved)
        );
        let plan = scheduler.plan(&contract("approved", &tasks), &sessions);
        assert_eq!(plan.dispatch, ["t2", "t1", "t6", "t7"]);
        assert_eq!(
            reasons(&plan),
            [
                ("t3".to_owned(), Hold::ScopeConflict),
                ("t4".to_owned(), Hold::DependencyNotDone),
                ("t5".to_owned(), Hold::StatusNotRunnable),
                ("t8".to_owned(), Hold::WorkerLimit),
            ]
        );
        assert_eq!(plan.waiting[0].detail, "src/a is held by PA-t2.");
        assert_eq!(plan.waiting[3].detail, "No workers capacity left.");
        let again = scheduler.plan(&contract("running", &tasks), &sessions);
        assert_eq!(
            again.dispatch,
            Vec::<String>::new(),
            "a dispatched task is not dispatched twice"
        );
        scheduler.release("t2");
        let mut finished = tasks.clone();
        finished[1]["status"] = json!("done");
        let freed = scheduler.plan(&contract("running", &finished), &sessions);
        assert_eq!(
            freed.dispatch,
            ["t3"],
            "the freed slot goes to the next task in order"
        );
        assert_eq!(
            freed.waiting.last().map(|h| h.reason),
            Some(Hold::WorkerLimit)
        );
    }
}
