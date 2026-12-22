//! What the work-items service reaches outside itself: the port of Node's `WorkItemPorts`
//! (`workItemService.ts`). `real_ports` serves them from the host (herdr link, ledger, runners,
//! files, git) and from Node (reverse calls for the coordinator, the judge and the runtime); the
//! service's tests serve them from fakes.
//!
//! Views that Node keeps as JSON stay `serde_json::Value` in Node's shapes: a run's view
//! (`ClaudeRunView`/`AgyRunView`), a run's start input (`ClaudeRunStart`/`AgyRunStart`, numbers as
//! numbers), the Claude Code status and the state the service publishes.

use pa_domain::company::work_items::model::{ParsedWorkItems, WorkItemsFile};
use pa_domain::company::work_items::worktree::{
    CommandPlan, CommandResult, SquadWorktree, WorktreeRemoval,
};
use pa_protocol::messages::{CompanyRole, HerdrAgentStatus, LedgerOverlapScan, OmpAgentInfo};
use pa_rpc::BoxFuture;
use serde_json::Value;
use tokio::sync::watch;

/// A port call that failed, as the Node error the service would have caught.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortError {
    /// `error.message` (what `describe(error)` clips).
    pub message: String,
    /// The `CompanyError` code, when Node threw one (`company_pool_full`, …).
    pub code: Option<String>,
}

/// The code of a reverse call Node got before the instance's dispose ended its wait for the answer.
pub(crate) const OUTCOME_UNKNOWN: &str = "rpc_outcome_unknown";

impl PortError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
        }
    }

    /// A call Node may have run, whose answer the dispose cut off: no answer to act on.
    pub(crate) fn outcome_unknown() -> Self {
        Self {
            message: "rpc connection closed before the answer".to_owned(),
            code: Some(OUTCOME_UNKNOWN.to_owned()),
        }
    }

    pub(crate) fn is_outcome_unknown(&self) -> bool {
        self.code.as_deref() == Some(OUTCOME_UNKNOWN)
    }
}

/// One herdr pane, as far as work items care (`WorkItemPaneView`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PaneView {
    pub pane_id: String,
    pub status: HerdrAgentStatus,
    pub cwd: Option<String>,
    pub workspace_id: Option<String>,
    pub kind: Option<String>,
}

/// What the roster answers at one moment (`WorkItemRosterView`).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct RosterView {
    pub available: bool,
    pub panes: Vec<PaneView>,
}

/// A hibernated herdr session (`roster.sleeping()`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SleepingPane {
    pub pane_id: String,
    pub cwd: Option<String>,
}

/// `roster.startAgent` input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentStart {
    pub cwd: String,
    /// `omp`, `claude` or `agy`.
    pub kind: String,
    pub name: String,
    pub args: Vec<String>,
}

/// One omp session of the folder (`WorkItemSessionView`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionView {
    pub id: String,
    pub status: String,
    pub role: String,
    pub cwd: Option<String>,
}

/// What the board can pick from (`WorkItemCatalog`).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Catalog {
    pub repos: Vec<String>,
    pub agents: Vec<OmpAgentInfo>,
    pub claude_agents: Vec<String>,
}

/// Which runner a run uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RunKind {
    Claude,
    Agy,
}

/// Node's `AbortSignal` for a judge turn: the service aborts, the port listens.
#[derive(Debug, Clone)]
pub(crate) struct Abort(watch::Sender<bool>);

impl Default for Abort {
    fn default() -> Self {
        Self(watch::Sender::new(false))
    }
}

impl Abort {
    pub(crate) fn abort(&self) {
        self.0.send_replace(true);
    }

    /// Resolves once aborted.
    pub(crate) async fn aborted(&self) {
        let mut seen = self.0.subscribe();
        let _ = seen.wait_for(|aborted| *aborted).await;
    }
}

/// Cancels what `schedule` armed (`schedule`'s returned function).
pub(crate) type CancelTimer = Box<dyn FnOnce() + Send>;

/// Everything the service reaches outside itself (`WorkItemPorts`).
pub(crate) trait Ports: Send + Sync {
    // roster: herdr (`WorkItemRoster`)
    fn panes(&self) -> RosterView;
    fn prompt(&self, pane_id: &str, text: &str) -> BoxFuture<Result<(), PortError>>;
    fn screen_text(&self, pane_id: &str) -> BoxFuture<Result<String, PortError>>;
    /// `roster.lastReply`: `None` when the transcript is unknown.
    fn pane_last_reply(&self, pane_id: &str) -> BoxFuture<Option<String>>;
    fn sleeping(&self) -> Vec<SleepingPane>;
    /// `roster.startAgent`; `None` when Node has no herdr link (the method is absent there).
    fn start_agent(&self, input: AgentStart) -> Option<BoxFuture<Result<String, PortError>>>;

    // sessions: Node's coordinator (`WorkItemSessions`)
    fn sessions(&self) -> Vec<SessionView>;
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        mode: &str,
        request_id: &str,
    ) -> BoxFuture<Result<(), PortError>>;
    fn open_chat(
        &self,
        cwd: &str,
        role: CompanyRole,
        workstream_key: &str,
    ) -> BoxFuture<Result<String, PortError>>;
    fn wake(&self, session_id: &str) -> BoxFuture<Result<(), PortError>>;
    fn park(&self, session_id: &str) -> BoxFuture<Result<bool, PortError>>;
    fn session_last_reply(&self, session_id: &str) -> BoxFuture<Option<String>>;

    // persistence and worktrees
    fn load(&self) -> BoxFuture<Result<ParsedWorkItems, PortError>>;
    fn save(&self, file: WorkItemsFile) -> BoxFuture<Result<(), PortError>>;
    fn create_worktree(
        &self,
        repo: &str,
        short_id: &str,
    ) -> BoxFuture<Result<SquadWorktree, PortError>>;
    fn remove_worktree(
        &self,
        repo: &str,
        worktree: &SquadWorktree,
    ) -> BoxFuture<Result<WorktreeRemoval, PortError>>;
    fn worktree_exists(&self, worktree: &SquadWorktree) -> bool;
    /// `prepareWorktree`; `None` when Node has none.
    fn prepare_worktree(
        &self,
        folder: &str,
        repo: &str,
        worktree: &str,
    ) -> Option<BoxFuture<Result<(), PortError>>>;

    // what the service tells
    /// After each commit: `{message, archived, settings}` (Node's `publish`, then its change listeners).
    fn publish(&self, state: Value);
    /// An item reached a settled state (Node's `onItemSettled` listeners): the item as the board sees it.
    fn item_settled(&self, item: Value);

    // clock, ids, machine
    fn now(&self) -> i64;
    fn new_id(&self) -> String;
    fn schedule(&self, ms: u64, run: Box<dyn FnOnce() + Send>) -> CancelTimer;
    fn catalog(&self) -> BoxFuture<Result<Catalog, PortError>>;
    fn free_memory_bytes(&self) -> u64;
    fn free_disk_bytes(&self, repo_path: &str) -> BoxFuture<Result<u64, PortError>>;

    // judge and conflicts
    fn judge(&self, prompt: String, abort: Abort) -> BoxFuture<Result<String, PortError>>;
    fn overlaps(&self) -> BoxFuture<Result<Vec<LedgerOverlapScan>, PortError>>;
    fn board_watching(&self) -> bool;

    // Claude Code and agy runs (`ClaudeRuns`/`AgyRuns`): `start` answers the run id at once and
    // `view` then answers the running view; every later change calls the `on_run_change` listener.
    fn run_start(&self, kind: RunKind, input: Value) -> String;
    fn run_view(&self, kind: RunKind, run_id: &str) -> Option<Value>;
    fn run_kill(&self, kind: RunKind, run_id: &str);
    fn run_forget(&self, kind: RunKind, run_id: &str);
    /// Sets the one listener (the service subscribes once at load; `None` unsubscribes).
    fn on_run_change(&self, listener: Option<Box<dyn Fn() + Send + Sync>>);
    /// `claudeAuth.current()`: `{state, checkedAt?}`.
    fn claude_status(&self) -> Value;
    /// `claudeAuth.check(force)`.
    fn claude_check(&self, force: bool) -> BoxFuture<Value>;
    /// `claudeMcp.names(projectPaths)`.
    fn claude_mcp_names(&self, project_paths: &[String]) -> Vec<String>;
    /// `claudeMcp.configFor(projectPath, names)`.
    fn claude_mcp_config(&self, project_path: &str, names: &[String]) -> String;

    // squad and runtime (Node)
    fn is_compact_squad_proposal(&self, proposal_id: &str) -> bool;
    fn set_live_runner_limits(&self, live: u64, retained: u64);

    // git, gh and PowerShell (cloud handoff and delivery)
    fn run_command(&self, plan: CommandPlan) -> BoxFuture<CommandResult>;
    fn fast_handoff_script(&self) -> String;
    fn read_handoff(&self, worktree_path: &str) -> BoxFuture<Result<Option<String>, PortError>>;
    fn write_handoff(&self, worktree_path: &str, content: &str)
    -> BoxFuture<Result<(), PortError>>;
}
