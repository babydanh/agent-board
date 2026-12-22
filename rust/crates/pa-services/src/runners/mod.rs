//! The `runners` slice: the Claude Code and agy work-item runs, the leader and judge turns, the
//! Claude Code auth probe and the Claude MCP source (task 3.3, design 12b.4.3).
//!
//! Wire (Node's stub is `server/src/rust/runners.ts`; every method is `runners.<name>`):
//! - `claudeStart` and `agyStart` carry Node's run id and answer `{}`. The run's views come back as
//!   `claudeView` and `agyView` notifications (the whole view, the pid in the first); the one that
//!   ends the run is the lossless frame that closes its handle. `views` answers every view of the
//!   caller's generation, for a resync.
//! - `claudeKill`, `claudeForget`, `agyKill`, `agyForget` stop the process tree first.
//! - `claudeAuthCheck {force}` answers the status; the probe's cache is per Node generation.
//! - `turn` runs one leader or judge turn and answers `{text}` or a `SquadLeaderError`; it has no
//!   deadline of its own. `cancel {id}` stops it (Node's `AbortSignal`); `turnLive` notifications carry
//!   an omp turn's progress.
//! - `$replica` is `{mcpConfig}`: the sanitized Claude config as text (see `mcp`).
//!
//! Scope of what this slice creates: runs, turns and the auth cache belong to one Node generation (a
//! generation's end kills them: they are children of the host, not of Node); the MCP replica
//! belongs to the host. Nothing is per folder or per socket.

mod auth;
mod exec;
mod machine;
mod mcp;
mod run;
mod turn;
mod wire;

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

pub use pa_os::tree;

use pa_domain::company::agy::cli as agy_cli;
use pa_domain::company::claude::cli::{self as claude_cli, RunArgs};
use pa_rpc::{BoxFuture, Hub, REPLICA_METHOD, Registry, RpcError, Service};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::slices::SliceHandles;
use exec::Cancel;
pub(crate) use machine::Kind as RunKind;
use machine::Kind;
pub(crate) use run::ViewSink;
use run::{Launch, RunCell};

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "runners";

/// Test seam: how long a work-item run may go before its process tree is stopped, in milliseconds.
pub const RUN_TIMEOUT_MS_ENV: &str = "PIXEL_AGENTS_RUNNERS_RUN_TIMEOUT_MS";
/// Test seam: how often the Claude config is looked at while a Node is attached, in milliseconds.
pub const CONFIG_POLL_MS_ENV: &str = "PIXEL_AGENTS_RUNNERS_CONFIG_POLL_MS";

/// Longest a work-item run may go: 30 minutes.
const RUN_TIMEOUT: Duration = Duration::from_mins(30);
/// Longest final result kept on a run, in characters.
const RESULT_MAX_CHARS: usize = 4000;
/// How often the Claude config is looked at.
const CONFIG_POLL: Duration = Duration::from_secs(1);
/// Stdout one agy run may print before its process is stopped.
const AGY_STDOUT_MAX_BYTES: usize = 4 * 1024 * 1024;

/// What the runners read from outside. User tools (`claude`, `agy`) stay PATH lookups, as Node's
/// `spawn` finds them.
#[derive(Debug, Clone)]
pub struct RunnersSettings {
    /// The Claude Code program.
    pub claude: OsString,
    /// The Antigravity program.
    pub agy: OsString,
    /// Longest a work-item run may go.
    pub run_timeout: Duration,
    /// Longest final result kept on a run, in characters.
    pub result_max_chars: usize,
    /// The user's Claude config (`.claude.json` in the home folder), when the home is known.
    pub claude_config: Option<PathBuf>,
    /// How often the Claude config is looked at while a Node is attached.
    pub config_poll: Duration,
    /// Where the temporary files of runs and turns go.
    pub temp_dir: PathBuf,
}

impl Default for RunnersSettings {
    fn default() -> Self {
        Self::from_lookup(|_| None)
    }
}

impl RunnersSettings {
    /// The defaults with the overrides `lookup` returns; one that is not a positive number is ignored.
    #[must_use]
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let millis = |name: &str| {
            lookup(name)
                .and_then(|value| value.trim().parse::<u64>().ok())
                .filter(|value| *value > 0)
                .map(Duration::from_millis)
        };
        #[cfg(windows)]
        let home = lookup("USERPROFILE");
        #[cfg(not(windows))]
        let home = lookup("HOME");
        Self {
            claude: OsString::from(claude_cli::COMMAND),
            agy: OsString::from(agy_cli::COMMAND),
            run_timeout: millis(RUN_TIMEOUT_MS_ENV).unwrap_or(RUN_TIMEOUT),
            result_max_chars: RESULT_MAX_CHARS,
            claude_config: home
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".claude.json")),
            config_poll: millis(CONFIG_POLL_MS_ENV).unwrap_or(CONFIG_POLL),
            temp_dir: std::env::temp_dir(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type RunKey = (u64, Kind, String);

/// Everything the service keeps, by Node generation.
struct State {
    runs: Mutex<HashMap<RunKey, Arc<RunCell>>>,
    /// Runs other slices started in process (work items): Node's `views`, kills and forgets never
    /// see them; a generation's end kills them as it kills Node's.
    internal: Mutex<HashMap<RunKey, Arc<RunCell>>>,
    turns: Mutex<HashMap<(u64, String), Arc<Cancel>>>,
    /// Generations whose Node ended: a frame of theirs still read starts nothing. Locked after
    /// `runs` or `turns`, never before, so a start either sees its generation closed or is in the
    /// map the close drains.
    closed: Mutex<BTreeSet<u64>>,
    auth: auth::AuthProbe,
    mcp: Arc<mcp::McpReplica>,
}

impl State {
    /// A Node generation ended: its runs and turns are stopped, not left to outlive it.
    fn close_generation(&self, generation: u64) {
        let mut runs: Vec<Arc<RunCell>> = {
            let mut all = lock(&self.runs);
            lock(&self.closed).insert(generation);
            let keys: Vec<RunKey> = all
                .keys()
                .filter(|key| key.0 == generation)
                .cloned()
                .collect();
            keys.iter().filter_map(|key| all.remove(key)).collect()
        };
        {
            let mut all = lock(&self.internal);
            all.retain(|key, cell| {
                if key.0 != generation {
                    return true;
                }
                runs.push(Arc::clone(cell));
                false
            });
        }
        for cell in runs {
            cell.kill();
        }
        let turns: Vec<Arc<Cancel>> = {
            let mut all = lock(&self.turns);
            let keys: Vec<(u64, String)> = all
                .keys()
                .filter(|key| key.0 == generation)
                .cloned()
                .collect();
            keys.iter().filter_map(|key| all.remove(key)).collect()
        };
        for cancel in turns {
            cancel.cancel();
        }
    }

    fn is_closed(&self, generation: u64) -> bool {
        lock(&self.closed).contains(&generation)
    }
}

/// The runners service; it lives as long as the host and serves each Node in turn.
pub struct Runners {
    hub: Hub,
    settings: Arc<RunnersSettings>,
    state: Arc<State>,
    attached: AtomicBool,
}

impl Runners {
    /// A service that publishes through `hub`.
    #[must_use]
    pub fn new(hub: Hub, settings: RunnersSettings) -> Self {
        let mcp = mcp::McpReplica::new(
            hub.clone(),
            settings.claude_config.clone(),
            settings.config_poll,
        );
        Self {
            hub,
            settings: Arc::new(settings),
            state: Arc::new(State {
                runs: Mutex::default(),
                internal: Mutex::default(),
                turns: Mutex::default(),
                closed: Mutex::default(),
                auth: auth::AuthProbe::default(),
                mcp,
            }),
            attached: AtomicBool::new(false),
        }
    }

    /// Stops the runs and turns of `generation` (the host calls it when that Node ends).
    pub fn close_generation(&self, generation: u64) {
        self.state.close_generation(generation);
    }

    fn find(&self, generation: u64, kind: Kind, id: &str) -> Option<Arc<RunCell>> {
        lock(&self.state.runs)
            .get(&(generation, kind, id.to_owned()))
            .cloned()
    }

    /// Adds a run and starts its task; a repeated id, or a generation that has closed, is refused.
    /// A run with a `sink` is another slice's (kept apart from Node's runs).
    fn launch(
        &self,
        generation: u64,
        kind: Kind,
        id: &str,
        machine: machine::Machine,
        launch: Launch,
        sink: Option<ViewSink>,
    ) -> Result<Value, RpcError> {
        let map = if sink.is_some() {
            &self.state.internal
        } else {
            &self.state.runs
        };
        let cell = RunCell::new(self.hub.clone(), kind, id.to_owned(), machine, sink);
        {
            let mut runs = lock(map);
            if self.state.is_closed(generation) {
                return Err(RpcError::NotConnected);
            }
            let key = (generation, kind, id.to_owned());
            if runs.contains_key(&key) {
                return Err(RpcError::InvalidParams(format!("run {id} already exists")));
            }
            runs.insert(key, Arc::clone(&cell));
        }
        tokio::spawn(run::drive(cell, Arc::clone(&self.settings), launch));
        Ok(json!({}))
    }

    fn claude_start(
        &self,
        generation: u64,
        params: Value,
        sink: Option<ViewSink>,
    ) -> Result<Value, RpcError> {
        let start: wire::ClaudeStart = parse(params)?;
        let path = run::mcp_config_path(&self.settings.temp_dir, &start.run_id);
        let args = claude_cli::run_args(&RunArgs {
            edit: start.mode == "edit",
            permission: &start.permission,
            allowed_tools: &start.allowed_tools,
            session_id: &start.session_id,
            resume: start.resume,
            agent: start.agent.as_deref(),
            max_turns: &start.max_turns,
            max_budget_usd: &start.max_budget_usd,
            mcp_config_path: &path.to_string_lossy(),
        });
        let launch = Launch {
            program: self.settings.claude.clone(),
            args,
            cwd: PathBuf::from(&start.cwd),
            prompt: start.prompt,
            mcp_file: Some((path, start.mcp_config)),
            stdout_cap: None,
        };
        self.launch(
            generation,
            Kind::Claude,
            &start.run_id,
            run::claude_machine(&start.session_id),
            launch,
            sink,
        )
    }

    fn agy_start(
        &self,
        generation: u64,
        params: Value,
        sink: Option<ViewSink>,
    ) -> Result<Value, RpcError> {
        let start: wire::AgyStart = parse(params)?;
        let timeout_ms = u64::try_from(self.settings.run_timeout.as_millis()).unwrap_or(u64::MAX);
        let launch = Launch {
            program: self.settings.agy.clone(),
            args: agy_cli::worker_args(timeout_ms, start.conversation_id.as_deref()),
            cwd: PathBuf::from(&start.cwd),
            prompt: start.prompt,
            mcp_file: None,
            stdout_cap: Some(AGY_STDOUT_MAX_BYTES),
        };
        self.launch(
            generation,
            Kind::Agy,
            &start.run_id,
            run::agy_machine(start.conversation_id.as_deref()),
            launch,
            sink,
        )
    }

    /// Starts a run for another slice of this process (work items, which require runners): `params`
    /// are those of `claudeStart`/`agyStart`, and every view goes to `sink`, the last one included.
    ///
    /// # Errors
    /// Bad params, a repeated run id, or a generation that has closed (`NotConnected`).
    pub(crate) fn start_internal(
        &self,
        generation: u64,
        kind: RunKind,
        params: Value,
        sink: ViewSink,
    ) -> Result<(), RpcError> {
        match kind {
            Kind::Claude => self.claude_start(generation, params, Some(sink)),
            Kind::Agy => self.agy_start(generation, params, Some(sink)),
        }
        .map(drop)
    }

    /// Prints the process evidence the contract tests look for (design 12b.7) once: on Node's first
    /// call, or when a Node folder's work items, served in this process, take their runs from here.
    pub(crate) fn note_attached(&self) {
        if !self.attached.swap(true, Ordering::SeqCst) {
            // The host's stdout may be closed; the line is evidence, not a duty.
            use std::io::Write as _;
            let _ = writeln!(std::io::stdout(), "pa-services: {NAME} attached");
        }
    }

    /// Kills (and with `forget` drops) a run another slice started; an unknown run is ignored.
    pub(crate) fn stop_internal(&self, generation: u64, kind: RunKind, run_id: &str, forget: bool) {
        let key = (generation, kind, run_id.to_owned());
        let cell = lock(&self.state.internal).get(&key).cloned();
        if let Some(cell) = cell {
            cell.kill();
        }
        if forget {
            lock(&self.state.internal).remove(&key);
        }
    }

    /// Node's `check(force)` for another slice of this process.
    pub(crate) async fn auth_check(&self, generation: u64, force: bool) -> Value {
        self.state
            .auth
            .check(generation, force, &self.settings)
            .await
    }

    /// The sanitized Claude config as text, read fresh (`None`: missing or not JSON).
    pub(crate) fn mcp_config(&self) -> Option<String> {
        self.state.mcp.current()
    }

    fn stop(
        &self,
        generation: u64,
        kind: Kind,
        params: Value,
        forget: bool,
    ) -> Result<Value, RpcError> {
        let target: wire::RunRef = parse(params)?;
        if let Some(cell) = self.find(generation, kind, &target.run_id) {
            cell.kill();
            if forget {
                lock(&self.state.runs).remove(&(generation, kind, target.run_id));
            }
        }
        Ok(Value::Null)
    }

    fn views(&self, generation: u64) -> Value {
        let (mut claude, mut agy) = (Vec::new(), Vec::new());
        for ((owner, kind, _), cell) in lock(&self.state.runs).iter() {
            if *owner == generation {
                match kind {
                    Kind::Claude => claude.push(cell.view()),
                    Kind::Agy => agy.push(cell.view()),
                }
            }
        }
        json!({ "claude": claude, "agy": agy })
    }

    fn turn(&self, generation: u64, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let turn: wire::Turn = match parse(params) {
            Ok(turn) => turn,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let cancel = Cancel::new();
        let key = (generation, turn.id.clone());
        {
            let mut turns = lock(&self.state.turns);
            if self.state.is_closed(generation) {
                return Box::pin(async { Err(RpcError::NotConnected) });
            }
            turns.insert(key.clone(), Arc::clone(&cancel));
        }
        let guard = TurnGuard {
            state: Arc::clone(&self.state),
            key,
        };
        let (hub, settings) = (self.hub.clone(), Arc::clone(&self.settings));
        let (answer, answered) = tokio::sync::oneshot::channel();
        // The turn runs on its own task, as a run does: a peer that leaves aborts only this call's
        // wait, and the turn stays registered (so its generation's close still stops it) until it ended.
        tokio::spawn(async move {
            let result = turn::run_turn(hub, settings, turn, cancel).await;
            drop(guard);
            let _ = answer.send(result);
        });
        Box::pin(async move {
            answered.await.unwrap_or_else(|_| {
                Err(RpcError::service(
                    "Error",
                    None,
                    "the turn ended without an answer".to_owned(),
                ))
            })
        })
    }

    fn cancel(&self, generation: u64, params: Value) -> Result<Value, RpcError> {
        let target: wire::Cancel = parse(params)?;
        if let Some(cancel) = lock(&self.state.turns).get(&(generation, target.id)) {
            cancel.cancel();
        }
        Ok(Value::Null)
    }
}

/// Removes a turn from the registry when its task ends, however it ends.
struct TurnGuard {
    state: Arc<State>,
    key: (u64, String),
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        lock(&self.state.turns).remove(&self.key);
    }
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|error| RpcError::InvalidParams(error.to_string()))
}

fn ready(result: Result<Value, RpcError>) -> BoxFuture<Result<Value, RpcError>> {
    Box::pin(async move { result })
}

impl Service for Runners {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        self.note_attached();
        if method == REPLICA_METHOD {
            return ready(Ok(self.state.mcp.snapshot()));
        }
        // A peer that announced no generation owns nothing here (as the supervisor slice).
        let Some(generation) = self.hub.generation() else {
            return ready(Err(RpcError::NotConnected));
        };
        match method {
            "claudeStart" => ready(self.claude_start(generation, params, None)),
            "agyStart" => ready(self.agy_start(generation, params, None)),
            "claudeKill" => ready(self.stop(generation, Kind::Claude, params, false)),
            "claudeForget" => ready(self.stop(generation, Kind::Claude, params, true)),
            "agyKill" => ready(self.stop(generation, Kind::Agy, params, false)),
            "agyForget" => ready(self.stop(generation, Kind::Agy, params, true)),
            "views" => ready(Ok(self.views(generation))),
            "cancel" => ready(self.cancel(generation, params)),
            "turn" => self.turn(generation, params),
            "claudeAuthCheck" => {
                let check: wire::AuthCheck = serde_json::from_value(params).unwrap_or_default();
                let (state, settings) = (Arc::clone(&self.state), Arc::clone(&self.settings));
                Box::pin(
                    async move { Ok(state.auth.check(generation, check.force, &settings).await) },
                )
            }
            other => ready(Err(RpcError::MethodNotFound(other.to_owned()))),
        }
    }
}

/// Adds this slice's service to `registry` (the one registration path) and the hook that stops a
/// closed Node generation's runs.
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let runners = Arc::new(Runners::new(
        registry.hub(),
        RunnersSettings::from_lookup(|name| std::env::var(name).ok()),
    ));
    // Published for the slices that require runners (work items start their runs in process).
    handles.insert(NAME, Arc::clone(&runners));
    let state = Arc::clone(&runners.state);
    handles.on_generation_closed(Box::new(move |generation| {
        let state = Arc::clone(&state);
        Box::pin(async move { state.close_generation(generation) })
    }));
    registry.with(NAME, runners)
}
