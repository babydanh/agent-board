//! In-memory ports and a fixture for the service's tests. Time moves only through `elapse`, and
//! scheduled checks run only when it is called.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pa_domain::company::work_items::catalog::bundled_agents;
use pa_domain::company::work_items::model::{WorkItemsFile, parse_work_items_file};
use pa_domain::company::work_items::worktree::{
    CommandPlan, CommandResult, SquadWorktree, WorktreeRemoval,
};
use pa_protocol::messages::{CompanyRole, HerdrAgentStatus, LedgerOverlapScan};
use pa_rpc::{BoxFuture, RpcError};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::WorkItemService;
use crate::work_items::ports::{PaneView, SleepingPane};

use super::{
    Abort, AgentStart, CancelTimer, Catalog, PortError, Ports, RosterView, RunKind, SessionView,
};

pub(super) const T0: i64 = 1_777_622_400_000; // 2026-05-01T08:00:00.000Z
pub(super) const PANE_A: &str = "wA:p1";
pub(super) const REPO: &str = "/work/folder/app";

/// One timer the service armed.
struct Timer {
    run: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    cancelled: Arc<AtomicBool>,
}

/// One Claude Code or agy run the service started.
#[derive(Clone)]
pub(super) struct FakeRun {
    pub kind: RunKind,
    pub input: Value,
    pub view: Value,
    pub killed: bool,
}

/// A judge turn waiting for the test to answer it.
struct JudgeCall {
    prompt: String,
    answer: Option<oneshot::Sender<Result<String, PortError>>>,
}

/// Answers the git, gh and PowerShell calls a test scripts.
type CommandHandler = Box<dyn FnMut(&CommandPlan) -> CommandResult + Send>;

/// What the fake serves and records.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one switch per port the tests flip"
)]
pub(super) struct Data {
    pub panes: Vec<PaneView>,
    pub herdr_available: bool,
    pub prompts: Vec<(String, String)>,
    pub prompt_error: Option<String>,
    pub screen: String,
    pub reply: Option<String>,
    pub session_reply: Option<String>,
    pub sessions: Vec<SessionView>,
    /// `(session id, text, mode)`.
    pub submits: Vec<(String, String, String)>,
    pub chats_opened: usize,
    /// `(cwd, role)`.
    pub opened_with: Vec<(String, String)>,
    pub opened_keys: Vec<String>,
    pub sleeping: Vec<SleepingPane>,
    pub compact_runs: HashSet<String>,
    pub pool_full: bool,
    /// `(repo, short id)`.
    pub worktrees_started: Vec<(String, String)>,
    pub worktrees_made: Vec<(String, String)>,
    pub worktree_error: Option<String>,
    pub worktree_on_disk: bool,
    pub remove_outcome: WorktreeRemoval,
    pub worktrees_removed: Vec<String>,
    /// While `Some(false)`, removing a worktree waits: a slow `git worktree remove`.
    pub remove_gate: Option<tokio::sync::watch::Sender<bool>>,
    /// How many worktree removals began.
    pub removes_started: usize,
    /// While `Some(false)`, making a worktree waits: a slow `git worktree add`.
    pub worktree_gate: Option<tokio::sync::watch::Sender<bool>>,
    pub disk_checks: Vec<String>,
    pub saves: Vec<WorkItemsFile>,
    pub save_error: Option<String>,
    pub repos: Vec<String>,
    pub claude_agents: Vec<String>,
    pub free_bytes: u64,
    pub free_disk: u64,
    pub published: Vec<Value>,
    pub settled: Vec<Value>,
    pub now: i64,
    pub loaded: Option<WorkItemsFile>,
    pub runs: HashMap<String, FakeRun>,
    pub run_starts: Vec<String>,
    pub forgotten: Vec<String>,
    pub claude_status: Value,
    pub claude_checks: usize,
    pub overlaps: Vec<LedgerOverlapScan>,
    pub board_watching: bool,
    pub commands: Vec<CommandPlan>,
    pub command_handler: Option<CommandHandler>,
    pub handoffs: HashMap<String, String>,
    pub start_agent: bool,
    pub start_agent_error: Option<String>,
    pub started_agents: Vec<AgentStart>,
    pub prepare: bool,
    pub prepare_error: Option<String>,
    pub prepared: Vec<(String, String, String)>,
    pub live_limits: Vec<(u64, u64)>,
    pub parked: Vec<String>,
    pub woken: Vec<String>,
    /// Reverse calls (`submit`, `openChat`) Node got but whose answer the dispose cut off.
    pub unknown: HashSet<&'static str>,
    timers: Vec<Timer>,
    judge_calls: Vec<JudgeCall>,
    listener: Option<Arc<dyn Fn() + Send + Sync>>,
    next_id: u64,
    next_run: u64,
}

/// In-memory ports.
pub(super) struct Fake {
    data: Mutex<Data>,
    me: std::sync::Weak<Fake>,
}

impl Fake {
    pub(super) fn new() -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            data: Mutex::new(Data {
                panes: Vec::new(),
                herdr_available: true,
                prompts: Vec::new(),
                prompt_error: None,
                screen: String::new(),
                reply: None,
                session_reply: None,
                sessions: Vec::new(),
                submits: Vec::new(),
                chats_opened: 0,
                opened_with: Vec::new(),
                opened_keys: Vec::new(),
                sleeping: Vec::new(),
                compact_runs: HashSet::new(),
                pool_full: false,
                worktrees_started: Vec::new(),
                worktrees_made: Vec::new(),
                worktree_error: None,
                worktree_on_disk: true,
                remove_outcome: WorktreeRemoval::Removed,
                worktrees_removed: Vec::new(),
                remove_gate: None,
                removes_started: 0,
                worktree_gate: None,
                disk_checks: Vec::new(),
                saves: Vec::new(),
                save_error: None,
                repos: Vec::new(),
                claude_agents: Vec::new(),
                free_bytes: 8 << 30,
                free_disk: 20 << 30,
                published: Vec::new(),
                settled: Vec::new(),
                now: T0,
                loaded: None,
                runs: HashMap::new(),
                run_starts: Vec::new(),
                forgotten: Vec::new(),
                claude_status: json!({"state": "ready"}),
                claude_checks: 0,
                overlaps: Vec::new(),
                board_watching: false,
                commands: Vec::new(),
                command_handler: None,
                handoffs: HashMap::new(),
                start_agent: false,
                start_agent_error: None,
                started_agents: Vec::new(),
                prepare: false,
                prepare_error: None,
                prepared: Vec::new(),
                live_limits: Vec::new(),
                parked: Vec::new(),
                woken: Vec::new(),
                unknown: HashSet::new(),
                timers: Vec::new(),
                judge_calls: Vec::new(),
                listener: None,
                next_id: 0,
                next_run: 0,
            }),
        })
    }

    /// The data, locked. Never hold it across an await.
    pub(super) fn d(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets a run's view fields and tells the listener, as a CLI run changing does.
    pub(super) fn update_run(&self, run_id: &str, patch: &Value) {
        let listener = {
            let mut d = self.d();
            if let Some(run) = d.runs.get_mut(run_id) {
                for (key, value) in patch.as_object().into_iter().flatten() {
                    run.view[key] = value.clone();
                }
            }
            d.listener.clone()
        };
        if let Some(listener) = listener {
            listener();
        }
    }

    /// The id of the newest run of this kind.
    pub(super) fn last_run(&self, kind: RunKind) -> Option<String> {
        let d = self.d();
        d.run_starts
            .iter()
            .rev()
            .find(|id| d.runs.get(*id).is_some_and(|run| run.kind == kind))
            .cloned()
    }

    /// Answers the oldest judge turn that is still waiting. False when none waits.
    pub(super) fn answer_judge(&self, answer: Result<&str, &str>) -> bool {
        let mut d = self.d();
        let Some(call) = d.judge_calls.iter_mut().find(|call| call.answer.is_some()) else {
            return false;
        };
        let reply = answer.map(str::to_owned).map_err(PortError::new);
        call.answer.take().is_some_and(|tx| tx.send(reply).is_ok())
    }

    /// The prompts the judge was asked, oldest first.
    pub(super) fn judge_prompts(&self) -> Vec<String> {
        self.d()
            .judge_calls
            .iter()
            .map(|call| call.prompt.clone())
            .collect()
    }

    pub(super) fn set_pane(&self, pane_id: &str, status: HerdrAgentStatus) {
        if let Some(pane) = self
            .d()
            .panes
            .iter_mut()
            .find(|pane| pane.pane_id == pane_id)
        {
            pane.status = status;
        }
    }

    pub(super) fn add_pane(
        &self,
        pane_id: &str,
        status: HerdrAgentStatus,
        cwd: Option<&str>,
        kind: Option<&str>,
    ) {
        self.d().panes.push(PaneView {
            pane_id: pane_id.to_owned(),
            status,
            cwd: cwd.map(str::to_owned),
            workspace_id: None,
            kind: kind.map(str::to_owned),
        });
    }

    pub(super) fn add_session(&self, id: &str, status: &str, role: &str, cwd: Option<&str>) {
        self.d().sessions.push(SessionView {
            id: id.to_owned(),
            status: status.to_owned(),
            role: role.to_owned(),
            cwd: cwd.map(str::to_owned),
        });
    }

    /// A handle on this fake for futures that outlive the call.
    fn handle(&self) -> Arc<Self> {
        self.me
            .upgrade()
            .expect("the fake is alive while a port call runs")
    }

    fn ok<T: Send + 'static>(value: T) -> BoxFuture<Result<T, PortError>> {
        Box::pin(async move { Ok(value) })
    }
}

impl Ports for Fake {
    fn panes(&self) -> RosterView {
        let d = self.d();
        RosterView {
            available: d.herdr_available,
            panes: d.panes.clone(),
        }
    }

    fn prompt(&self, pane_id: &str, text: &str) -> BoxFuture<Result<(), PortError>> {
        let mut d = self.d();
        if let Some(error) = d.prompt_error.clone() {
            return Box::pin(async move { Err(PortError::new(error)) });
        }
        d.prompts.push((pane_id.to_owned(), text.to_owned()));
        Self::ok(())
    }

    fn screen_text(&self, _pane_id: &str) -> BoxFuture<Result<String, PortError>> {
        Self::ok(self.d().screen.clone())
    }

    fn pane_last_reply(&self, _pane_id: &str) -> BoxFuture<Option<String>> {
        let reply = self.d().reply.clone();
        Box::pin(async move { reply })
    }

    fn sleeping(&self) -> Vec<SleepingPane> {
        self.d().sleeping.clone()
    }

    fn start_agent(&self, input: AgentStart) -> Option<BoxFuture<Result<String, PortError>>> {
        let mut d = self.d();
        if !d.start_agent {
            return None;
        }
        if let Some(error) = d.start_agent_error.clone() {
            return Some(Box::pin(async move { Err(PortError::new(error)) }));
        }
        let pane = format!("wA:new{}", d.started_agents.len() + 1);
        d.started_agents.push(input);
        Some(Box::pin(async move { Ok(pane) }))
    }

    fn sessions(&self) -> Vec<SessionView> {
        self.d().sessions.clone()
    }

    fn submit(
        &self,
        session_id: &str,
        text: &str,
        mode: &str,
        _request_id: &str,
    ) -> BoxFuture<Result<(), PortError>> {
        let mut d = self.d();
        d.submits
            .push((session_id.to_owned(), text.to_owned(), mode.to_owned()));
        if d.unknown.contains("submit") {
            return Box::pin(async { Err(PortError::outcome_unknown()) });
        }
        Self::ok(())
    }

    fn open_chat(
        &self,
        cwd: &str,
        role: CompanyRole,
        workstream_key: &str,
    ) -> BoxFuture<Result<String, PortError>> {
        let mut d = self.d();
        if d.unknown.contains("openChat") {
            d.chats_opened += 1;
            return Box::pin(async { Err(PortError::outcome_unknown()) });
        }
        if d.pool_full {
            return Box::pin(async {
                Err(PortError {
                    message: "Đã đủ phiên omp đang chạy.".to_owned(),
                    code: Some("company_pool_full".to_owned()),
                })
            });
        }
        d.chats_opened += 1;
        let id = format!("chat-{}", d.chats_opened);
        let role = serde_json::to_value(role)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        d.opened_with.push((cwd.to_owned(), role.clone()));
        d.opened_keys.push(workstream_key.to_owned());
        d.sessions.push(SessionView {
            id: id.clone(),
            status: "idle".to_owned(),
            role,
            cwd: Some(cwd.to_owned()),
        });
        Self::ok(id)
    }

    fn wake(&self, session_id: &str) -> BoxFuture<Result<(), PortError>> {
        let mut d = self.d();
        d.woken.push(session_id.to_owned());
        if let Some(session) = d
            .sessions
            .iter_mut()
            .find(|session| session.id == session_id)
        {
            session.status = "idle".to_owned();
        }
        Self::ok(())
    }

    fn park(&self, session_id: &str) -> BoxFuture<Result<bool, PortError>> {
        let mut d = self.d();
        let parked = match d
            .sessions
            .iter_mut()
            .find(|session| session.id == session_id)
        {
            Some(session) if session.status == "idle" => {
                session.status = "parked".to_owned();
                true
            }
            _ => false,
        };
        if parked {
            d.parked.push(session_id.to_owned());
        }
        Self::ok(parked)
    }

    fn session_last_reply(&self, _session_id: &str) -> BoxFuture<Option<String>> {
        let reply = self.d().session_reply.clone();
        Box::pin(async move { reply })
    }

    fn load(
        &self,
    ) -> BoxFuture<Result<pa_domain::company::work_items::model::ParsedWorkItems, PortError>> {
        let mut parsed = parse_work_items_file(None);
        if let Some(file) = self.d().loaded.clone() {
            parsed.file = file;
        }
        Self::ok(parsed)
    }

    fn save(&self, file: WorkItemsFile) -> BoxFuture<Result<(), PortError>> {
        let mut d = self.d();
        if let Some(error) = d.save_error.clone() {
            return Box::pin(async move { Err(PortError::new(error)) });
        }
        d.saves.push(file);
        Self::ok(())
    }

    fn create_worktree(
        &self,
        repo: &str,
        short_id: &str,
    ) -> BoxFuture<Result<SquadWorktree, PortError>> {
        let (error, gate) = {
            let mut d = self.d();
            d.worktrees_started
                .push((repo.to_owned(), short_id.to_owned()));
            (
                d.worktree_error.clone(),
                d.worktree_gate
                    .as_ref()
                    .map(tokio::sync::watch::Sender::subscribe),
            )
        };
        let (repo, short_id) = (repo.to_owned(), short_id.to_owned());
        let this = self.handle();
        Box::pin(async move {
            if let Some(error) = error {
                return Err(PortError::new(error));
            }
            if let Some(mut gate) = gate {
                let _ = gate.wait_for(|open| *open).await;
            }
            this.d()
                .worktrees_made
                .push((repo.clone(), short_id.clone()));
            Ok(SquadWorktree {
                path: format!("{repo}/.worktrees/squad-{short_id}"),
                branch: format!("squad-{short_id}"),
            })
        })
    }

    fn remove_worktree(
        &self,
        _repo: &str,
        worktree: &SquadWorktree,
    ) -> BoxFuture<Result<WorktreeRemoval, PortError>> {
        let mut d = self.d();
        d.removes_started += 1;
        let outcome = d.remove_outcome;
        if outcome == WorktreeRemoval::Removed {
            d.worktrees_removed.push(worktree.path.clone());
        }
        let gate = d
            .remove_gate
            .as_ref()
            .map(tokio::sync::watch::Sender::subscribe);
        Box::pin(async move {
            if let Some(mut gate) = gate {
                let _ = gate.wait_for(|open| *open).await;
            }
            Ok(outcome)
        })
    }

    fn worktree_exists(&self, _worktree: &SquadWorktree) -> bool {
        self.d().worktree_on_disk
    }

    fn prepare_worktree(
        &self,
        folder: &str,
        repo: &str,
        worktree: &str,
    ) -> Option<BoxFuture<Result<(), PortError>>> {
        let mut d = self.d();
        if !d.prepare {
            return None;
        }
        d.prepared
            .push((folder.to_owned(), repo.to_owned(), worktree.to_owned()));
        let error = d.prepare_error.clone();
        Some(Box::pin(async move {
            error.map_or(Ok(()), |error| Err(PortError::new(error)))
        }))
    }

    fn publish(&self, state: Value) {
        self.d().published.push(state);
    }

    fn item_settled(&self, item: Value) {
        self.d().settled.push(item);
    }

    fn now(&self) -> i64 {
        self.d().now
    }

    fn new_id(&self) -> String {
        let mut d = self.d();
        d.next_id += 1;
        format!(
            "{:08x}-0000-4000-8000-{:012x}",
            0x1000_0000 + d.next_id,
            d.next_id
        )
    }

    fn schedule(&self, _ms: u64, run: Box<dyn FnOnce() + Send>) -> CancelTimer {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.d().timers.push(Timer {
            run: Mutex::new(Some(run)),
            cancelled: Arc::clone(&cancelled),
        });
        Box::new(move || cancelled.store(true, Ordering::SeqCst))
    }

    fn catalog(&self) -> BoxFuture<Result<Catalog, PortError>> {
        let d = self.d();
        Self::ok(Catalog {
            repos: d.repos.clone(),
            agents: bundled_agents(),
            claude_agents: d.claude_agents.clone(),
        })
    }

    fn free_memory_bytes(&self) -> u64 {
        self.d().free_bytes
    }

    fn free_disk_bytes(&self, repo_path: &str) -> BoxFuture<Result<u64, PortError>> {
        let mut d = self.d();
        d.disk_checks.push(repo_path.to_owned());
        Self::ok(d.free_disk)
    }

    fn judge(&self, prompt: String, abort: Abort) -> BoxFuture<Result<String, PortError>> {
        let (tx, rx) = oneshot::channel();
        self.d().judge_calls.push(JudgeCall {
            prompt,
            answer: Some(tx),
        });
        Box::pin(async move {
            tokio::select! {
                () = abort.aborted() => Err(PortError::new("aborted")),
                answer = rx => answer.unwrap_or_else(|_| Err(PortError::new("judge dropped"))),
            }
        })
    }

    fn overlaps(&self) -> BoxFuture<Result<Vec<LedgerOverlapScan>, PortError>> {
        Self::ok(self.d().overlaps.clone())
    }

    fn board_watching(&self) -> bool {
        self.d().board_watching
    }

    fn run_start(&self, kind: RunKind, input: Value) -> String {
        let mut d = self.d();
        d.next_run += 1;
        let prefix = if kind == RunKind::Claude {
            "claude"
        } else {
            "agy"
        };
        let id = format!("{prefix}-run-{}", d.next_run);
        let mut view = json!({"runId": id, "state": "running", "started": false});
        if kind == RunKind::Claude {
            view["sessionId"] = input["sessionId"].clone();
        }
        d.runs.insert(
            id.clone(),
            FakeRun {
                kind,
                input,
                view,
                killed: false,
            },
        );
        d.run_starts.push(id.clone());
        id
    }

    fn run_view(&self, _kind: RunKind, run_id: &str) -> Option<Value> {
        self.d().runs.get(run_id).map(|run| run.view.clone())
    }

    fn run_kill(&self, _kind: RunKind, run_id: &str) {
        if let Some(run) = self.d().runs.get_mut(run_id) {
            run.killed = true;
        }
    }

    fn run_forget(&self, _kind: RunKind, run_id: &str) {
        let listener = {
            let mut d = self.d();
            d.runs.remove(run_id);
            d.forgotten.push(run_id.to_owned());
            d.listener.clone()
        };
        // The real Claude runs tell their listener synchronously when a run is forgotten.
        if let Some(listener) = listener {
            listener();
        }
    }

    fn on_run_change(&self, listener: Option<Box<dyn Fn() + Send + Sync>>) {
        self.d().listener = listener.map(Arc::from);
    }

    fn claude_status(&self) -> Value {
        self.d().claude_status.clone()
    }

    fn claude_check(&self, _force: bool) -> BoxFuture<Value> {
        let status = {
            let mut d = self.d();
            d.claude_checks += 1;
            d.claude_status.clone()
        };
        Box::pin(async move { status })
    }

    fn claude_mcp_names(&self, _project_paths: &[String]) -> Vec<String> {
        Vec::new()
    }

    fn claude_mcp_config(&self, project_path: &str, names: &[String]) -> String {
        format!("mcp:{project_path}:{}", names.join(","))
    }

    fn is_compact_squad_proposal(&self, proposal_id: &str) -> bool {
        self.d().compact_runs.contains(proposal_id)
    }

    fn set_live_runner_limits(&self, live: u64, retained: u64) {
        self.d().live_limits.push((live, retained));
    }

    fn run_command(&self, plan: CommandPlan) -> BoxFuture<CommandResult> {
        let mut d = self.d();
        let result = match d.command_handler.as_mut() {
            Some(handler) => handler(&plan),
            None => CommandResult {
                code: 0,
                stdout: String::new(),
                stderr: String::new(),
            },
        };
        d.commands.push(plan);
        Box::pin(async move { result })
    }

    fn fast_handoff_script(&self) -> String {
        "C:/scripts/fast-handoff.ps1".to_owned()
    }

    fn read_handoff(&self, worktree_path: &str) -> BoxFuture<Result<Option<String>, PortError>> {
        Self::ok(self.d().handoffs.get(worktree_path).cloned())
    }

    fn write_handoff(
        &self,
        worktree_path: &str,
        content: &str,
    ) -> BoxFuture<Result<(), PortError>> {
        self.d()
            .handoffs
            .insert(worktree_path.to_owned(), content.to_owned());
        Self::ok(())
    }
}

/// A fake plus the service on it.
pub(super) struct Fixture {
    pub fake: Arc<Fake>,
    pub svc: Arc<WorkItemService>,
}

impl Fixture {
    /// A service on a fresh fake, loaded.
    pub(super) async fn open() -> Self {
        Self::open_with(Fake::new()).await
    }

    pub(super) async fn open_with(fake: Arc<Fake>) -> Self {
        let svc = WorkItemService::new(
            "/work/folder".to_owned(),
            Arc::clone(&fake) as Arc<dyn Ports>,
        );
        assert!(svc.load().await.is_ok(), "load failed");
        svc.settled().await;
        Self { fake, svc }
    }

    /// Moves the clock forward and runs every scheduled check still pending, then waits for the pass.
    pub(super) async fn elapse(&self, ms: i64) {
        let due: Vec<Timer> = {
            let mut d = self.fake.d();
            d.now += ms;
            std::mem::take(&mut d.timers)
        };
        for timer in due {
            if timer.cancelled.load(Ordering::SeqCst) {
                continue;
            }
            let run = timer
                .run
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(run) = run {
                run();
            }
        }
        self.settle().await;
    }

    /// Runs a pass and waits for it and the saves it queued (not for judge turns).
    pub(super) async fn settle(&self) {
        self.svc.reconcile_now().await;
        self.svc.settled().await;
    }

    /// One command, as the Node stub sends it: `requestId` is added to an object argument.
    pub(super) async fn call(&self, member: &str, mut args: Vec<Value>) -> Result<Value, RpcError> {
        if let Some(Value::Object(map)) = args.first_mut() {
            map.entry("requestId")
                .or_insert_with(|| json!(self.fake.new_id()));
        }
        let out = self.svc.call(member, args).await;
        self.svc.settled().await;
        out
    }

    /// A command that must succeed.
    pub(super) async fn ok(&self, member: &str, command: Value) -> Value {
        match self.call(member, vec![command]).await {
            Ok(value) => value,
            Err(error) => panic!("{member} refused: {error:?}"),
        }
    }

    /// A `create` that must succeed; the new item's id.
    pub(super) async fn create(&self, command: Value) -> String {
        self.ok("create", command)
            .await
            .as_str()
            .map_or_default(str::to_owned)
    }

    /// A command that must refuse: its code and message.
    pub(super) async fn refusal(&self, member: &str, command: Value) -> (Option<String>, String) {
        match self.call(member, vec![command]).await {
            Err(RpcError::Service { code, message, .. }) => (code, message),
            other => panic!("{member} did not refuse: {other:?}"),
        }
    }

    /// The board's items, as the wire carries them.
    pub(super) fn items(&self) -> Vec<Value> {
        self.svc.state()["message"]["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn item(&self, id: &str) -> Value {
        self.items()
            .into_iter()
            .find(|item| item["id"] == id)
            .unwrap_or(Value::Null)
    }

    pub(super) fn status(&self, id: &str) -> String {
        self.item(id)["status"]
            .as_str()
            .unwrap_or("missing")
            .to_owned()
    }

    /// An item's history lines, oldest first.
    pub(super) fn history(&self, id: &str) -> Vec<String> {
        self.item(id)["history"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|event| event["message"].as_str().map(str::to_owned))
            .collect()
    }
}
