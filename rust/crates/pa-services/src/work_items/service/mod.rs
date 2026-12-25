//! The work items service: Node's `WorkItemService` (`workItemService.ts`) on the `Ports` trait.
//!
//! One service owns one folder's items. Commands, the status pass, the judge, the cloud handoff and
//! the delivery probes all go through one state behind a mutex that is never held across an await.
//! Whatever must outlive a command (a pass, a judge turn, a save) runs as a tracked task, so
//! `idle` can wait for all of it. Timers only go through `Ports::schedule`, the clock through
//! `Ports::now`, and ids through `Ports::new_id`.
//!
//! Deviations from Node, each kept as close to it as the port allows:
//! - Node's change listeners also see non-commit publishes (progress, holds); here `publish` is the
//!   only output, and the host fans it out.
//! - `load` kicks a first pass, so items recovered from the file start without waiting for a trigger.
//! - The cloud and delivery ports are always present (Node leaves them optional).
//! - After an await the service checks that an item is still the one it started with (by `ItemRef`),
//!   where Node compares object identity.
//! - A run's pid arrives with a later view, because the Rust run start answers the id at once.
//! - `dispose` aborts the judge turns only; tasks that already started finish on their own.

mod args;
mod cloud;
mod commands;
mod errors;
mod items;
mod judge;
mod pass;
mod rules;
mod runs;
mod state;
mod timers;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests_commands;
#[cfg(test)]
mod tests_judge;
#[cfg(test)]
mod tests_lifecycle;
#[cfg(test)]
mod tests_pass;
#[cfg(test)]
mod tests_runs;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use pa_domain::company::work_items::model::{WORK_ITEM_GRACE_MS, WORK_ITEM_HOLD_RETRY_MS};
use pa_rpc::{BoxFuture, RpcError};
use serde_json::Value;
use tokio::sync::{oneshot, watch};

use super::ports::{
    Abort, AgentStart, CancelTimer, Catalog, PortError, Ports, RosterView, RunKind, SessionView,
};
use errors::{Refusal, Res, plain};
use state::{Core, State};
use timers::{TimerHub, TimerKind, Tracker, Writer, lock};

/// How many answered request ids the service remembers (Node's `REQUEST_MEMORY_MAX`).
const REQUEST_MEMORY_MAX: usize = 256;
/// The pause between delivery checks.
const DELIVERY_CHECK_MS: u64 = 2 * 60_000;
/// The least time between two fetches of one repo's origin.
const DELIVERY_FETCH_MS: u64 = 5 * 60_000;
/// The first delivery check after load.
const DELIVERY_FIRST_CHECK_MS: u64 = 15_000;
/// How long a git call of the cloud handoff may run.
const CLOUD_GIT_TIMEOUT_MS: u64 = 120_000;
/// How long a gh call may run.
const CLOUD_GH_TIMEOUT_MS: u64 = 30_000;
/// How long the fast-handoff script may run.
const FAST_HANDOFF_TIMEOUT_MS: u64 = 5 * 60_000;
/// The least time between two reads of the open cloud Issues.
const CLOUD_ISSUE_CHECK_MS: u64 = 5 * 60_000;
/// The repository the cloud handoff opens its Issues in.
const CLOUD_REPOSITORY: &str = "babydanh/agent-orchestrator";
/// How long a squad session may sit idle before it is parked.
const SQUAD_PARK_IDLE_MS: u64 = 15 * 60_000;
/// The least time between two conflict checks of the maintenance tick.
const CONFLICT_RECHECK_MS: u64 = 2 * 60_000;
/// The maintenance tick.
const MAINTENANCE_MS: u64 = 60_000;
/// One pass covers a burst of CLI run output for this long.
const CLAUDE_PROGRESS_MS: u64 = 1000;
/// The grace window after a dispatch.
const GRACE_MS: u64 = WORK_ITEM_GRACE_MS;
/// The wait before a held item is tried again.
const HOLD_RETRY_MS: u64 = WORK_ITEM_HOLD_RETRY_MS;
/// How long a run's progress waits, so that many reports build and send the state once.
const RUN_PROGRESS_MS: u64 = 1_000;

/// The loop that runs the status pass: whether one is running and the id of the newest one.
struct PassLoop {
    running: bool,
    id: u64,
}

/// One folder's work items.
pub(super) struct WorkItemService {
    core: Arc<Core>,
    st: Mutex<State>,
    pass_loop: Mutex<PassLoop>,
    /// The id of the newest pass loop that ended.
    loop_done: watch::Sender<u64>,
}

impl WorkItemService {
    /// A service for one folder; call `load` before any command.
    pub(super) fn new(workspace_path: String, ports: Arc<dyn Ports>) -> Arc<Self> {
        Arc::new_cyclic(|me| {
            let core = Arc::new(Core {
                me: me.clone(),
                hub: TimerHub::new(Arc::clone(&ports), me.clone()),
                ports,
                workspace: workspace_path,
                track: Tracker::new(),
                writer: Writer::new(),
                again: std::sync::atomic::AtomicBool::new(false),
                disposed: std::sync::atomic::AtomicBool::new(false),
                claude_notify_pending: std::sync::atomic::AtomicBool::new(false),
            });
            Self {
                st: Mutex::new(State::new(Arc::clone(&core))),
                core,
                pass_loop: Mutex::new(PassLoop {
                    running: false,
                    id: 0,
                }),
                loop_done: watch::Sender::new(0),
            }
        })
    }

    /// The state, locked. Never held across an await.
    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.st)
    }

    fn this(&self) -> Result<Arc<Self>, RpcError> {
        self.core
            .me
            .upgrade()
            .ok_or_else(|| RpcError::from(plain("the work items service is gone")))
    }

    /// Reads the folder's file and catalog. Call once, before any command.
    pub(super) fn load(&self) -> BoxFuture<Result<(), RpcError>> {
        let this = self.this();
        Box::pin(async move { this?.load_now().await })
    }

    async fn load_now(self: Arc<Self>) -> Result<(), RpcError> {
        let parsed = self
            .core
            .ports
            .load()
            .await
            .map_err(|error| RpcError::from(Refusal::from(error)))?;
        {
            let mut st = self.st();
            let file = parsed.file;
            st.revision = file.revision;
            st.next_sequence = file.next_sequence;
            st.roles = file.roles;
            st.settings = file.settings;
            st.apply_runtime_limits();
            st.squad_session_ids = file.squad_session_ids;
            st.squad_session_repos = file.squad_session_repos;
            for item in file.items {
                st.items.insert(item);
            }
            let me = self.core.me.clone();
            self.core.ports.on_run_change(Some(Box::new(move || {
                if let Some(service) = me.upgrade() {
                    service.on_run_change();
                }
            })));
            st.recover_claude_runs();
            st.recover_agy_runs();
        }
        self.refresh_catalog().await;
        {
            let mut st = self.st();
            // A running item from before this start gets its grace check again.
            if st
                .items
                .iter()
                .any(|item| item.status == pa_protocol::messages::WorkItemStatus::Running)
            {
                st.schedule_grace_check();
            }
            st.ensure_maintenance();
        }
        self.schedule_delivery_check(DELIVERY_FIRST_CHECK_MS);
        self.kick();
        Ok(())
    }

    /// Runs one command by its JS name, with the JSON arguments the Node stub sends (test fixtures;
    /// the instance answers through `call_then`).
    #[cfg(test)]
    pub(super) fn call(
        &self,
        member: &str,
        args: Vec<Value>,
    ) -> BoxFuture<Result<Value, RpcError>> {
        self.call_then(member, args, |result| result)
    }

    /// Runs one command and answers `finish(result)`, computed when the command ended. The command
    /// runs up to its first await here, so commands change the state in the order they arrive, as
    /// Node's do before their first await (§12b.2); the rest runs on a tracked task, so a caller
    /// that goes away (a closed pipe) does not stop it halfway and `idle` waits for it. The
    /// returned future only waits for the answer.
    pub(super) fn call_then(
        &self,
        member: &str,
        args: Vec<Value>,
        finish: impl FnOnce(Value) -> Value + Send + 'static,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let this = match self.this() {
            Ok(this) => this,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let member = member.to_owned();
        let mut body: BoxFuture<Result<Value, RpcError>> = Box::pin(async move {
            this.execute(&member, args)
                .await
                .map(finish)
                .map_err(RpcError::from)
        });
        if let Poll::Ready(answer) = body.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return Box::pin(async move { answer });
        }
        let (answer, answered) = oneshot::channel();
        self.core.track.spawn(async move {
            let _ = answer.send(body.await);
        });
        Box::pin(async move {
            answered
                .await
                .unwrap_or_else(|_| Err(plain("the work items command stopped").into()))
        })
    }

    async fn execute(self: &Arc<Self>, member: &str, args: Vec<Value>) -> Res<Value> {
        match member {
            "create" => self.create(args::create(&args)?).await,
            "createWorkItems" => {
                let (drafts, run) = args::batch(&args)?;
                self.create_work_items(drafts, run).await
            }
            "assign" => self.assign(args::assign(&args)?).await,
            "followUp" => self.follow_up(args::with_text(&args)?).await,
            "mark" => self.mark(args::mark(&args)?).await,
            "pushToCloud" => self.push_to_cloud(args::by_id(&args)?).await,
            "pullCloud" => self.pull_cloud(args::by_id(&args)?).await,
            "closeCloudIssue" => self.close_cloud_issue(args::close_issue(&args)?).await,
            "cancel" => self.cancel(args::cancel(&args)?).await,
            "note" => self.note(args::with_text(&args)?).await,
            "judgeAgain" => self.judge_again(args::by_id(&args)?).await,
            "cleanWorktree" => self.clean_worktree(args::by_id(&args)?).await,
            "setDependencies" => self.set_dependencies(args::set_dependencies(&args)?).await,
            "setRole" => self.set_role(args::set_role(&args)?).await,
            "setSettings" => self.set_settings(args::set_settings(&args)?).await,
            "restore" => {
                let id = args.first().and_then(Value::as_str).unwrap_or_default();
                self.restore(id).await
            }
            "checkClaude" => self.check_claude().await,
            "reconcileNow" => {
                self.reconcile_now().await;
                Ok(Value::Null)
            }
            "refreshDeliveries" => self.refresh_deliveries().await.map(|()| Value::Null),
            other => Err(plain(format!("unknown work items command: {other}"))),
        }
    }

    // --- the status pass loop ------------------------------------------------------------------

    /// Starts a pass loop, or asks the running one to run once more. The id says which loop covers
    /// the call; `None` once the service is disposed.
    pub(super) fn kick(self: &Arc<Self>) -> Option<u64> {
        if self.core.is_disposed() {
            return None;
        }
        let mut pass_loop = lock(&self.pass_loop);
        if pass_loop.running {
            self.core.again.store(true, Ordering::SeqCst);
            return Some(pass_loop.id);
        }
        pass_loop.running = true;
        pass_loop.id += 1;
        let id = pass_loop.id;
        drop(pass_loop);
        self.core
            .spawn(move |service| async move { service.run_loop(id).await });
        Some(id)
    }

    /// Passes run back to back while a call asked for one more; the last check is made under the
    /// loop lock, so a call that arrives as the loop ends starts a new loop instead of being lost.
    async fn run_loop(self: Arc<Self>, id: u64) {
        loop {
            self.core.again.store(false, Ordering::SeqCst);
            self.pass().await;
            let mut pass_loop = lock(&self.pass_loop);
            if self.core.again.load(Ordering::SeqCst) && !self.core.is_disposed() {
                continue;
            }
            pass_loop.running = false;
            drop(pass_loop);
            self.loop_done.send_replace(id);
            return;
        }
    }

    /// Runs the status pass now. Calls made while a pass runs join that pass, which runs again once
    /// more if anything changed. Resolves when the pass that covers the call is done.
    pub(super) async fn reconcile_now(self: &Arc<Self>) {
        let Some(id) = self.kick() else { return };
        let mut done = self.loop_done.subscribe();
        let _ = done.wait_for(|finished| *finished >= id).await;
    }

    /// Fire-and-forget form of `reconcile_now`, for triggers that have no caller to wait for.
    pub(super) fn schedule_reconcile(&self) {
        self.core.schedule_reconcile();
    }

    // --- timers ----------------------------------------------------------------------------------

    /// A timer armed through the hub fired.
    fn on_timer(self: &Arc<Self>, kind: TimerKind) {
        match kind {
            TimerKind::Grace => {
                self.kick();
            }
            TimerKind::HoldRetry => {
                self.st().hold_retry_pending = false;
                self.kick();
            }
            TimerKind::RunProgress => {
                let mut st = self.st();
                st.run_progress_pending = false;
                st.publish_state();
            }
            TimerKind::ClaudeProgress => {
                self.core
                    .claude_notify_pending
                    .store(false, Ordering::SeqCst);
                self.kick();
            }
            TimerKind::Maintenance => {
                {
                    let mut st = self.st();
                    st.maintenance_scheduled = false;
                    st.ensure_maintenance();
                }
                self.core
                    .spawn(|service| async move { service.maintain().await });
            }
            TimerKind::Delivery => self.run_delivery_check(),
        }
    }

    /// One maintenance tick: park idle squad sessions, and re-check conflicts when the board is open.
    async fn maintain(self: &Arc<Self>) {
        if self.core.is_disposed() {
            return;
        }
        if self.park_idle_squad_sessions().await.is_err() {
            return;
        }
        let due = {
            let st = self.st();
            st.now() - st.last_conflict_at.unwrap_or(0)
                >= i64::try_from(CONFLICT_RECHECK_MS).unwrap_or(i64::MAX)
        };
        if due && self.core.ports.board_watching() {
            self.refresh_conflicts().await;
        }
    }

    /// Parks the squad sessions that sat idle long enough. A session with open work, or one that is
    /// not idle, restarts its count.
    async fn park_idle_squad_sessions(&self) -> Result<(), PortError> {
        let ids = self.st().squad_session_ids.clone();
        for id in ids {
            if !self.session_idle_long_enough(&id) {
                continue;
            }
            if !self.core.ports.park(&id).await? {
                continue;
            }
            let mut st = self.st();
            st.idle_since.remove(&id);
            st.publish_state();
        }
        Ok(())
    }

    fn session_idle_long_enough(&self, id: &str) -> bool {
        let mut st = self.st();
        let idle = self
            .core
            .ports
            .sessions()
            .iter()
            .any(|session| session.id == id && session.status == "idle");
        if !idle || st.session_busy(id) {
            st.idle_since.remove(id);
            return false;
        }
        let now = st.now();
        let since = *st.idle_since.entry(id.to_owned()).or_insert(now);
        now - since >= i64::try_from(SQUAD_PARK_IDLE_MS).unwrap_or(i64::MAX)
    }

    // --- output and shutdown ----------------------------------------------------------------------

    /// `{message, archived, settings}` (test fixtures; the instance reads `state_with`).
    #[cfg(test)]
    pub(super) fn state(&self) -> Value {
        self.st().state_json()
    }

    /// The state with the version `version` reads, as one answer: both are read under the state
    /// lock, which every publish holds, so the version is the one of the content read.
    pub(super) fn state_with(&self, version: impl FnOnce() -> u64) -> Value {
        let st = self.st();
        let mut state = st.state_json();
        state["version"] = serde_json::json!(version());
        state
    }

    /// Stops what can stop at once: timers, the run listener, CLI runs, judge turns. A pass or a save
    /// that already started finishes; `idle` waits for it.
    pub(super) fn dispose(&self) {
        self.core.disposed.store(true, Ordering::SeqCst);
        let mut st = self.st();
        if let Some(timer) = st.delivery_timer.take() {
            self.core.hub.cancel(timer);
        }
        self.core.ports.on_run_change(None);
        // Runs in flight stop with the board; the next start finds their items interrupted.
        let runs: Vec<(RunKind, String)> = st
            .items
            .iter()
            .filter_map(|item| match item.assignee.kind {
                pa_protocol::messages::WorkItemAssigneeKind::Claude => {
                    item.claude_run_id.clone().map(|run| (RunKind::Claude, run))
                }
                pa_protocol::messages::WorkItemAssigneeKind::Agy => st
                    .agy_run_ids
                    .get(&item.id)
                    .cloned()
                    .map(|run| (RunKind::Agy, run)),
                _ => None,
            })
            .collect();
        for (kind, run) in runs {
            self.core.ports.run_kill(kind, &run);
        }
        for (_, (_, abort)) in st.judge_runs.drain() {
            abort.abort();
        }
        drop(st);
        self.core.hub.cancel_all();
    }

    /// Test fixtures: resolves once no pass runs and every save queued so far ended. Unlike `idle`
    /// it does not wait for judge turns, which the fake answers only when a test says so.
    #[cfg(test)]
    pub(super) async fn settled(&self) {
        loop {
            let running = {
                let pass_loop = lock(&self.pass_loop);
                pass_loop.running.then_some(pass_loop.id)
            };
            if let Some(id) = running {
                let mut done = self.loop_done.subscribe();
                let _ = done.wait_for(|finished| *finished >= id).await;
                continue;
            }
            self.core.writer.settle().await;
            if !lock(&self.pass_loop).running {
                return;
            }
        }
    }

    /// Test fixtures: resolves once every task of the service ended, without sealing the saves.
    #[cfg(test)]
    pub(super) async fn quiet(&self) {
        self.core.track.quiet().await;
    }

    /// Resolves once every task of the service ended, commands included; true when the last save
    /// reached the disk. From then on no commit is saved: the folder's lock is given back next, and
    /// another process may own the file (§12b.4.8, never two writers).
    pub(super) fn idle(&self) -> BoxFuture<bool> {
        let core = Arc::clone(&self.core);
        Box::pin(async move {
            core.track.quiet().await;
            core.writer.seal();
            // A save queued just before the seal still ends before the answer.
            core.track.quiet().await;
            !core.writer.last_failed()
        })
    }
}

impl State {
    /// Starts the maintenance tick once. Each tick parks idle squad sessions and re-checks conflicts.
    pub(super) fn ensure_maintenance(&mut self) {
        if self.maintenance_scheduled || self.core.is_disposed() {
            return;
        }
        self.maintenance_scheduled = true;
        self.core.hub.arm(MAINTENANCE_MS, TimerKind::Maintenance);
    }
}
