//! The live OMP runs of one folder: the run lifecycle of `companyRuntime.ts` (start, prompt,
//! native events, PTY exit, stop) over [`OmpBridge`] and a [`ProcessPort`].
//!
//! Locking: public commands hold the coordinator queue. What a run reports on its own (identity,
//! idle, exit) is written by one ordered job queue per folder that takes the coordinator queue per
//! job, so a command waiting on a run (a restart waiting for the bridge) never waits on a writer
//! that waits on it. Native events are read by one pump per run, PTY output and exits by one pump
//! per folder; neither awaits a write.
//!
//! Scope: one [`Runs`] per open folder ([`Folder::runs`]), bound when the registry opens it.
//! [`Runs::close`] stops every run and waits for the stops; dropping the folder drops the port,
//! which kills whatever is left.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use pa_domain::company::native_launch::{LaunchInput, resolve_native_launch};
use pa_domain::company::session_log::{SessionLogContext, SessionLogInput, session_log_directory};
use pa_os::omp_bridge::{
    BridgeConfig, DEFAULT_HANDSHAKE_TIMEOUT, DEFAULT_RPC_TIMEOUT, Delivery, OmpBridge,
};
use pa_protocol::messages::{
    CompanySession, CompanySessionLogEntryKind, CompanySessionStatus, PromptAttachment,
};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::company::coordinator::{self as co, Sink};
use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::handoff;
use crate::company::insight::parse_session_insight;
use crate::company::log_actor::LogActor;
use crate::company::omp::OsLaunchHost;
use crate::company::proc::{
    BoxFuture, EVENT_BUFFER, PortEvent, PortFactory, ProcessPort, SpawnSpec, pty_factory,
};
use crate::company::results::PendingReviewer;
use crate::company::rpc::RunRpc;
use crate::company::scheduler::Scheduler;

/// `COMPANY_DEFAULT_TERMINAL_COLS` / `ROWS` / `COMPANY_TERMINAL_NAME`.
const COLS: u16 = 120;
const ROWS: u16 = 32;
const TERM: &str = "xterm-256color";
/// `SKILL_NAME_LOG_LIMIT` and `SKILL_READ_LOG_PREFIX`.
const SKILL_NAME_LIMIT: usize = 300;
const SKILL_PREFIX: &str = "skill://";
/// `IMAGE_MEDIA_TYPES`: what the native runtime takes as content.
const IMAGE_MEDIA_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/// `COMPANY_ATTACHMENT_MAX_BYTES`.
const ATTACHMENT_MAX_BYTES: i64 = 6 * 1024 * 1024;
/// `ARTIFACT_PAGE_BYTES` of `companyRuntime.ts` (the store clamps a page to 64 KiB).
const ARTIFACT_PAGE_BYTES: f64 = 256.0 * 1024.0;
/// Bridge deliveries buffered before the bridge waits for the pump.
const DELIVERY_BUFFER: usize = 256;

/// The command that starts omp and the extension it loads.
#[derive(Debug, Clone)]
pub struct Launch {
    /// Executable.
    pub file: String,
    /// Arguments before the session flags.
    pub args: Vec<String>,
    /// The bridge extension.
    pub extension: String,
}

/// What a folder's runs are started with instead of the installed OMP and a real PTY (tests).
pub struct Setup {
    /// The process host.
    pub factory: PortFactory,
    /// The command; `None` resolves the installed OMP.
    pub launch: Option<Launch>,
    /// The catalog a launch resolves its model against; `None` with a launch means none.
    pub catalog: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Ready,
    Exited,
    Closed,
}

#[derive(Default)]
struct RunState {
    busy: bool,
    live_tools: BTreeMap<String, String>,
    stopping: bool,
    native_session_id: Option<String>,
    native_session_path: Option<String>,
    /// The newest insight the run pushed and no write has taken yet.
    insight: Option<Value>,
    /// Usage records the run reported and no write has taken yet, in report order.
    usage: Vec<Value>,
    /// Digests of the calls waiting on an approval question (`ActiveRun.approvals`).
    approvals: HashSet<String>,
}

/// One live run (`ActiveRun`).
pub struct Run {
    /// Board session.
    pub session_id: String,
    /// Its epoch.
    pub run_epoch: i64,
    /// Company role.
    pub role: String,
    /// `${sessionId}:${runEpoch}`: the PTY.
    key: String,
    bridge: OmpBridge,
    effective_model: String,
    phase: watch::Sender<Phase>,
    state: Mutex<RunState>,
    seq: AtomicI64,
}

impl Run {
    fn state(&self) -> MutexGuard<'_, RunState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next_seq(&self) -> i64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The run epoch as the terminal plane keys it.
    #[allow(clippy::cast_precision_loss, reason = "run epochs are small integers")]
    pub(crate) fn epoch(&self) -> f64 {
        self.run_epoch as f64
    }

    /// Marks a call as waiting on its approval; false when it already was.
    pub(crate) fn hold_approval(&self, digest: &str) -> bool {
        self.state().approvals.insert(digest.to_owned())
    }

    /// Approvals raised and not answered yet (their questions may still be on the way).
    pub(crate) fn held_approvals(&self) -> usize {
        self.state().approvals.len()
    }

    /// An answered approval releases exactly its call; false when the run never held it.
    pub(crate) fn release_approval(&self, digest: &str) -> bool {
        self.state().approvals.remove(digest)
    }

    /// The bridge of a run that is up (`assertActiveEpoch` + `requireBridge`).
    ///
    /// # Errors
    /// `omp_runner_not_running` once the process exited or the bridge closed.
    pub fn bridge(&self) -> Result<&OmpBridge, Failure> {
        if self.bridge.is_disposed() || *self.phase.borrow() != Phase::Ready {
            return Err(Failure::new(
                "omp_runner_not_running",
                "the OMP process is not accepting run operations",
            ));
        }
        Ok(&self.bridge)
    }

    /// Whether a turn or a tool is still running.
    #[must_use]
    pub fn busy(&self) -> bool {
        let state = self.state();
        state.busy || !state.live_tools.is_empty()
    }

    pub(crate) fn set_busy(&self, busy: bool) {
        self.state().busy = busy;
    }

    /// `${sessionId}:${runEpoch}`, the PTY key.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The native session the run reported, if any.
    #[must_use]
    pub fn native(&self) -> (Option<String>, Option<String>) {
        let state = self.state();
        (
            state.native_session_id.clone(),
            state.native_session_path.clone(),
        )
    }

    /// The model the run launched with.
    #[must_use]
    pub fn effective_model(&self) -> &str {
        &self.effective_model
    }
}

type Work = Box<dyn FnOnce(Arc<Folder>) -> BoxFuture<()> + Send>;

/// A write a run reports on its own; `key` names the write and the run (`idle:<session>:<epoch>`).
struct Job {
    key: String,
    work: Work,
}

/// The runs of one folder.
#[derive(Default)]
pub struct Runs {
    folder: OnceLock<Weak<Folder>>,
    setup: OnceLock<Setup>,
    port: OnceLock<Arc<dyn ProcessPort>>,
    log: OnceLock<LogActor>,
    jobs: OnceLock<mpsc::UnboundedSender<Job>>,
    active: Mutex<HashMap<String, Arc<Run>>>,
    closed: AtomicBool,
    /// Keys of the jobs queued and not yet started: one of each, see [`Runs::enqueue`].
    queued: Arc<Mutex<HashSet<String>>>,
    /// `UsageLedger`'s dedupe keys (`<nativeSessionId> <nativeEntryId>`), read from the
    /// journaled usage on first use.
    usage_seen: Mutex<Option<HashSet<String>>>,
    /// `handoffs`: the handoff each session last went idle with, carried into its next company
    /// turn until the session is reopened.
    handoffs: Mutex<HashMap<String, String>>,
    /// `childLeases`: native children admitted under the shared model-call budget, by spawn key,
    /// with the run (session, epoch) that holds each.
    child_leases: Mutex<HashMap<String, (String, i64)>>,
    /// The folder's `Scheduler` over its `WorkspaceLockTable`, made on first use.
    scheduler: Mutex<Option<Scheduler>>,
    /// `dispatching` and `dispatchPending`: one dispatch pass at a time, one more if asked meanwhile.
    dispatching: Mutex<(bool, bool)>,
    /// `dist/` of the board, as the last command that may start a run named it.
    dist_dir: Mutex<Option<PathBuf>>,
    /// `pendingReviewerDispatches`, oldest first; whether a drain of them is running, and whether
    /// a run went idle meanwhile (one more drain after it).
    reviewers: Mutex<(VecDeque<PendingReviewer>, bool, bool)>,
    /// The report request of each Contract that waits (`None`) or was given to a Judge session
    /// (`Some`): one at a time per Contract.
    report_claims: Mutex<HashMap<String, Option<String>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn random_hex(bytes: usize) -> Result<String, Failure> {
    let mut buffer = vec![0_u8; bytes];
    getrandom::fill(&mut buffer)
        .map_err(|e| Failure::new("company_command_failed", format!("no OS randomness: {e}")))?;
    Ok(buffer.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    }))
}

/// `resolveOmpBridgeEndpoint` with the runner's `socketDir`: on unix the private per-user
/// directory, since the company namespace is too deep for a socket path (`sun_path`).
fn endpoint(nonce: &str) -> Result<String, Failure> {
    if cfg!(windows) {
        return Ok(format!(r"\\.\pipe\pixel-agents-company-{}", &nonce[..32]));
    }
    // Node's runner gets this directory from companyBrokerSocketDir(), whose error it passes on.
    let dir = crate::company::broker::socket_dir().map_err(|_| {
        Failure::new(
            "company_broker_endpoint_not_private",
            "The company broker socket is not owner-only.",
        )
    })?;
    Ok(dir
        .join(format!("omp-bridge-{}.sock", &nonce[..16]))
        .to_string_lossy()
        .into_owned())
}

/// `buildOmpRunnerArgs` (no run of this engine is unattended).
fn runner_args(
    launch: &Launch,
    profile: &Value,
    session_dir: Option<&str>,
    resume: Option<&str>,
) -> Vec<String> {
    let text = |key: &str| profile[key].as_str().unwrap_or_default().to_owned();
    let mut args = launch.args.clone();
    args.extend([
        "--extension".to_owned(),
        launch.extension.clone(),
        "--model".to_owned(),
        text("requestedModel"),
        "--thinking".to_owned(),
        text("thinking"),
    ]);
    if text("toolsPolicy") != "omp" {
        args.extend(["--approval-mode".to_owned(), "write".to_owned()]);
    }
    if let Some(dir) = session_dir {
        args.extend(["--session-dir".to_owned(), dir.to_owned()]);
    }
    if let Some(resume) = resume.filter(|r| !r.is_empty()) {
        args.extend(["--resume".to_owned(), resume.to_owned()]);
    }
    args
}

/// The child's environment: this process's, `HERDR_*` removed, the bridge's added.
fn child_env(bridge: &[(&str, String)]) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = std::env::vars()
        .filter(|(key, _)| {
            // herdr's own variables would point omp at the board's pane; the host's RPC
            // secret is never handed to a model process.
            let key = key.to_ascii_uppercase();
            !key.starts_with("HERDR_") && !key.starts_with("PIXEL_AGENTS_RPC")
        })
        .collect();
    for (key, value) in bridge {
        env.insert((*key).to_owned(), value.clone());
    }
    env.insert("TERM".to_owned(), TERM.to_owned());
    env
}

type BridgeEnv = Vec<(&'static str, String)>;

/// Binds a run's bridge on a fresh endpoint with a fresh 256-bit nonce; the child's bridge env.
fn bind_bridge(
    folder: Weak<Folder>,
    session: &CompanySession,
    role: &str,
) -> Result<(OmpBridge, mpsc::Receiver<Delivery>, BridgeEnv), Failure> {
    let nonce = random_hex(32)?;
    let config = BridgeConfig {
        session_id: session.id.clone(),
        run_epoch: u64::try_from(session.run_epoch).unwrap_or_default(),
        role: role.to_owned(),
        endpoint: endpoint(&nonce)?,
        nonce: nonce.clone(),
        rpc_timeout: DEFAULT_RPC_TIMEOUT,
        handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
    };
    let env = vec![
        ("PIXEL_AGENTS_OMP_BRIDGE_SOCKET", config.endpoint.clone()),
        ("PIXEL_AGENTS_OMP_BRIDGE_TOKEN", nonce),
        ("PIXEL_AGENTS_OMP_BRIDGE_SESSION", session.id.clone()),
        (
            "PIXEL_AGENTS_OMP_BRIDGE_EPOCH",
            session.run_epoch.to_string(),
        ),
        ("PIXEL_AGENTS_OMP_BRIDGE_ROLE", role.to_owned()),
        (
            "PIXEL_AGENTS_OMP_BRIDGE_RPC_TIMEOUT_MS",
            DEFAULT_RPC_TIMEOUT.as_millis().to_string(),
        ),
    ];
    let rpc = Arc::new(RunRpc {
        folder,
        session_id: session.id.clone(),
        run_epoch: session.run_epoch,
    });
    let (tx, rx) = mpsc::channel(DELIVERY_BUFFER);
    let bridge = OmpBridge::bind(config, rpc, tx)
        .map_err(|e| Failure::new("omp_bridge_bind_failed", e.to_string()))?;
    Ok((bridge, rx, env))
}

struct SpecInput<'a> {
    folder_path: &'a str,
    namespace: &'a Path,
    session: &'a CompanySession,
    resume_file: Option<&'a str>,
    launch: &'a Launch,
    profile: &'a Value,
    bridge_env: &'a [(&'static str, String)],
}

/// The PTY spec of `OmpRunner.spawnSpec`: argv only, the session's own cwd.
fn spawn_spec(input: &SpecInput<'_>) -> SpawnSpec {
    let session = input.session;
    // A run on omp's own tools keeps omp's session folder; any other keeps its transcript in
    // the company namespace, never in the workspace.
    let session_dir = (input.profile["toolsPolicy"].as_str() != Some("omp")).then(|| {
        input
            .namespace
            .join("sessions")
            .join(&session.id)
            .to_string_lossy()
            .into_owned()
    });
    let resume = input
        .resume_file
        .map(str::to_owned)
        .or_else(|| session.native_session_id.clone());
    SpawnSpec {
        file: input.launch.file.clone(),
        args: runner_args(
            input.launch,
            input.profile,
            session_dir.as_deref(),
            resume.as_deref(),
        ),
        cwd: session
            .cwd
            .clone()
            .unwrap_or_else(|| input.folder_path.to_owned()),
        env: child_env(input.bridge_env),
        cols: COLS,
        rows: ROWS,
        term: TERM.to_owned(),
    }
}

/// What a start needs to know about the session.
pub struct StartRequest<'a> {
    /// The session record (at the epoch the run starts under).
    pub session: &'a CompanySession,
    /// The first turn (`OmpBridgeSendPrompt` JSON), if any.
    pub first_turn: Option<Value>,
    /// Record the run's identity and log the start (false under `controlSession`).
    pub persist: bool,
    /// The OMP session file to resume exactly.
    pub resume_file: Option<&'a str>,
    /// `dist/` of the board.
    pub dist_dir: &'a Path,
}

impl Runs {
    /// Binds the folder these runs belong to (once, when the registry opens it).
    pub fn bind(&self, folder: &Arc<Folder>) {
        let _ = self.folder.set(Arc::downgrade(folder));
    }

    /// Replaces the installed OMP and the real PTY (tests; before the first run).
    pub fn configure(&self, setup: Setup) {
        let _ = self.setup.set(setup);
    }

    fn weak(&self) -> Weak<Folder> {
        self.folder.get().cloned().unwrap_or_default()
    }

    /// The folder's session-log writer.
    pub fn log(&self, folder: &Folder) -> &LogActor {
        self.log.get_or_init(|| {
            let sink: Arc<OnceLock<Sink>> = folder.coordinator.sink_slot();
            let emit = Arc::new(move |session_id: &str, entry: Value| {
                if let Some(sink) = sink.get() {
                    sink(&json!({
                        "type": "companySessionLog", "sessionId": session_id, "replay": false, "entries": [entry],
                    }));
                }
            });
            let directory = session_log_directory(folder.store().namespace_dir());
            LogActor::start(directory, co::now, emit)
        })
    }

    /// `logEntry`: the entry is attributed to the session's active task.
    pub fn log_entry(
        &self,
        folder: &Folder,
        session_id: &str,
        run_epoch: i64,
        kind: CompanySessionLogEntryKind,
        text: &str,
    ) {
        let mut input = SessionLogInput::new(kind, run_epoch, text);
        input.task_id = active_task(folder, session_id);
        self.log(folder).record(session_id, input);
    }

    fn port(&self) -> Arc<dyn ProcessPort> {
        Arc::clone(self.port.get_or_init(|| {
            let (tx, rx) = mpsc::channel(EVENT_BUFFER);
            tokio::spawn(pump_port(self.weak(), rx));
            match self.setup.get() {
                Some(setup) => (setup.factory)(tx),
                None => pty_factory()(tx),
            }
        }))
    }

    #[cfg(test)]
    fn queued_jobs(&self) -> usize {
        lock(&self.queued).len()
    }

    /// Queues a run's write behind the folder's other writes. Each write reads the run and the
    /// state when it runs, so one already waiting covers a repeat: the queue holds at most one
    /// job per key (one per kind and live run), however fast a run reports.
    fn enqueue(&self, job: Job) {
        if !lock(&self.queued).insert(job.key.clone()) {
            return;
        }
        let jobs = self.jobs.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<Job>();
            let weak = self.weak();
            let queued = Arc::clone(&self.queued);
            tokio::spawn(async move {
                while let Some(job) = rx.recv().await {
                    let Some(folder) = weak.upgrade() else { break };
                    let turn = folder.coordinator.turn().await;
                    // Started: a report from here on needs a write of its own.
                    lock(&queued).remove(&job.key);
                    (job.work)(Arc::clone(&folder)).await;
                    drop(turn);
                }
            });
            tx
        });
        let _ = jobs.send(job);
    }

    /// Whether this native usage entry is new (`UsageLedger.record`'s duplicate check); the
    /// first call reads the folder's journaled usage, as `hydrateFromState` does.
    fn first_usage(&self, folder: &Folder, key: &str) -> bool {
        let mut seen = lock(&self.usage_seen);
        let seen = seen.get_or_insert_with(|| {
            let store = folder.store();
            store
                .state()
                .usage_index
                .values()
                .flatten()
                .map(|r| format!("{} {}", r.native_session_id, r.native_entry_id))
                .collect()
        });
        seen.insert(key.to_owned())
    }

    /// The handoff the session last went idle with.
    #[must_use]
    pub fn handoff(&self, session_id: &str) -> Option<String> {
        lock(&self.handoffs).get(session_id).cloned()
    }

    /// Admits a native child of `run` under `limit` model calls (`authorizeSubagent`): Some(true)
    /// for a key already admitted, Some(false) for a new lease, None when the budget is spent.
    /// The budget counts every live run, the dispatched work and the admitted children.
    pub(crate) fn admit_child(&self, key: &str, run: &Run, limit: usize) -> Option<bool> {
        let dispatched = lock(&self.scheduler)
            .as_ref()
            .map_or(0, |s| s.in_use().model_calls);
        let live = lock(&self.active).len();
        let mut leases = lock(&self.child_leases);
        if leases.contains_key(key) {
            return Some(true);
        }
        if live + dispatched + leases.len() >= limit {
            return None;
        }
        leases.insert(key.to_owned(), (run.session_id.clone(), run.run_epoch));
        Some(false)
    }

    /// `releaseChildLeases`.
    fn release_child_leases(&self, run: &Run) {
        lock(&self.child_leases)
            .retain(|_, (session, epoch)| !(*session == run.session_id && *epoch == run.run_epoch));
    }

    /// Runs `f` on the folder's scheduler.
    pub(crate) fn with_scheduler<T>(
        &self,
        folder: &Folder,
        f: impl FnOnce(&mut Scheduler) -> T,
    ) -> T {
        let mut scheduler = lock(&self.scheduler);
        f(scheduler.get_or_insert_with(|| Scheduler::new(Path::new(&folder.path))))
    }

    /// `scheduler.release`: a task's lock and leases go back.
    pub(crate) fn release_task(&self, task_id: &str) {
        if let Some(scheduler) = lock(&self.scheduler).as_mut() {
            scheduler.release(task_id);
        }
    }

    /// The board's `dist/` a dispatched run starts with, once a command named it.
    pub(crate) fn dist_dir(&self) -> Option<PathBuf> {
        lock(&self.dist_dir).clone()
    }

    /// `requestDispatch`: one pass of `drainDispatch` at a time; a request while one runs
    /// asks for exactly one more after it.
    pub(crate) fn request_dispatch(&self, dist_dir: Option<&Path>) {
        if let Some(dir) = dist_dir {
            *lock(&self.dist_dir) = Some(dir.to_path_buf());
        }
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        {
            let mut flags = lock(&self.dispatching);
            if flags.0 {
                flags.1 = true;
                return;
            }
            flags.0 = true;
        }
        let Some(folder) = self.weak().upgrade() else {
            lock(&self.dispatching).0 = false;
            return;
        };
        tokio::spawn(async move {
            loop {
                if let Err(error) = crate::company::drain::drain(&folder).await {
                    eprintln!("[Pixel Agents] a dispatch pass failed: {}", error.code);
                }
                let mut flags = lock(&folder.runs.dispatching);
                if !flags.1 || folder.runs.closed.load(Ordering::SeqCst) {
                    flags.0 = false;
                    return;
                }
                flags.1 = false;
            }
        });
    }

    /// Claims the report request of `contract_id`; false while one waits, or while the Judge
    /// it went to is still in that turn (`busy`).
    pub(crate) fn claim_report(&self, contract_id: &str, busy: impl Fn(&str) -> bool) -> bool {
        let mut claims = lock(&self.report_claims);
        match claims.get(contract_id) {
            Some(None) => return false,
            Some(Some(session)) if busy(session) => return false,
            _ => {}
        }
        claims.insert(contract_id.to_owned(), None);
        true
    }

    /// The claimed report request went to `session_id`; a turn that already ended (`busy`
    /// false) ends the claim.
    pub(crate) fn report_asked(
        &self,
        contract_id: &str,
        session_id: String,
        busy: impl Fn(&str) -> bool,
    ) {
        let mut claims = lock(&self.report_claims);
        if !busy(&session_id) {
            claims.remove(contract_id);
        } else if let Some(asked) = claims.get_mut(contract_id) {
            *asked = Some(session_id);
        }
    }

    /// The turn of `session_id` ended: a report request it held is no longer running.
    fn report_turn_ended(&self, session_id: &str) {
        lock(&self.report_claims).retain(|_, asked| asked.as_deref() != Some(session_id));
    }

    /// Nothing more to ask for `contract_id` (published, not due, or the request failed).
    pub(crate) fn release_report(&self, contract_id: &str) {
        lock(&self.report_claims).remove(contract_id);
    }

    /// Keeps a reviewer dispatch for the next idle run.
    pub(crate) fn queue_reviewer(&self, pending: PendingReviewer) {
        lock(&self.reviewers).0.push_back(pending);
    }

    /// The oldest waiting reviewer dispatch, left queued until [`Runs::reviewer_sent`].
    pub(crate) fn next_reviewer(&self) -> Option<PendingReviewer> {
        lock(&self.reviewers).0.front().cloned()
    }

    /// A waiting reviewer dispatch went out.
    pub(crate) fn reviewer_sent(&self, pending: &PendingReviewer) {
        let mut reviewers = lock(&self.reviewers);
        if reviewers.0.front() == Some(pending) {
            reviewers.0.pop_front();
        }
    }

    /// `drainPendingReviewerDispatches` after a run went idle: one drain at a time, and one more
    /// when a run goes idle during it (that run may be the one to park).
    fn drain_reviewers(&self) {
        {
            let mut reviewers = lock(&self.reviewers);
            if reviewers.0.is_empty() || self.closed.load(Ordering::SeqCst) {
                return;
            }
            if reviewers.1 {
                reviewers.2 = true;
                return;
            }
            reviewers.1 = true;
        }
        let Some(folder) = self.weak().upgrade() else {
            lock(&self.reviewers).1 = false;
            return;
        };
        tokio::spawn(async move {
            loop {
                crate::company::results::drain_pending(&folder).await;
                let mut reviewers = lock(&folder.runs.reviewers);
                if !reviewers.2 || folder.runs.closed.load(Ordering::SeqCst) {
                    reviewers.1 = false;
                    return;
                }
                reviewers.2 = false;
            }
        });
    }

    /// Drops a session's handoff (`reopenSession`).
    pub fn forget_handoff(&self, session_id: &str) {
        lock(&self.handoffs).remove(session_id);
    }

    /// Whether the folder closed its runs (no run starts any more).
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// The live run of a session at this epoch.
    #[must_use]
    pub fn live(&self, session_id: &str, run_epoch: i64) -> Option<Arc<Run>> {
        lock(&self.active)
            .get(session_id)
            .filter(|run| run.run_epoch == run_epoch)
            .cloned()
    }

    /// The live run of a session, whatever its epoch.
    #[must_use]
    pub fn of(&self, session_id: &str) -> Option<Arc<Run>> {
        lock(&self.active).get(session_id).cloned()
    }

    /// The sessions whose live run has a viewer on its terminal (Node's `attachedTerminalSessionIds`).
    #[must_use]
    pub fn viewed(&self, folder: &Folder) -> Vec<String> {
        // Copied out first: `Gateway::attach` takes the leases, then this map (`is_live`).
        let runs: Vec<Arc<Run>> = lock(&self.active).values().cloned().collect();
        runs.into_iter()
            .filter(|run| folder.terminal.has_viewer(&run.session_id, run.epoch()))
            .map(|run| run.session_id.clone())
            .collect()
    }

    /// `gateway.forgetRun` once `run` is no longer live; `claim` also drops the host's viewer
    /// claim (only after `terminalClosed` went out, so its viewer still gets that frame). A newer
    /// run under the same key keeps both.
    fn forget_viewers(&self, folder: &Folder, run: &Run, claim: bool) {
        if self.live(&run.session_id, run.run_epoch).is_some() {
            return;
        }
        folder.terminal.forget_run(&run.session_id, run.epoch());
        if claim {
            folder.host.drop_claim(&run.session_id, run.epoch());
        }
    }

    /// `liveCatalogRun`: the newest Director, else the newest run.
    #[must_use]
    pub fn catalog_run(&self) -> Option<Arc<Run>> {
        let mut runs: Vec<Arc<Run>> = lock(&self.active).values().cloned().collect();
        runs.sort_by_key(|r| std::cmp::Reverse(r.run_epoch));
        runs.iter()
            .find(|r| r.role == "director")
            .or_else(|| runs.first())
            .cloned()
    }

    fn launch(&self, dist_dir: &Path) -> Result<Launch, Failure> {
        if let Some(launch) = self.setup.get().and_then(|s| s.launch.clone()) {
            return Ok(launch);
        }
        let input = LaunchInput {
            runner_command: None,
            extension_path: None,
            helper_path: None,
            dist_dir: dist_dir.to_path_buf(),
        };
        let resolved = resolve_native_launch(&OsLaunchHost, input)
            .map_err(|error| Failure::new(error.code, error.message))?;
        Ok(Launch {
            file: resolved.command.file,
            args: resolved.command.args,
            extension: resolved.extension_path,
        })
    }

    /// The host catalog (cached 60 s); the configured one under a test launch.
    async fn host_catalog(&self, folder: &Folder, dist_dir: &Path) -> Result<Vec<Value>, Failure> {
        if let Some(setup) = self.setup.get().filter(|s| s.launch.is_some()) {
            return setup.catalog.clone().ok_or_else(|| {
                Failure::new("model_catalog_unavailable", "no catalog is configured")
            });
        }
        folder
            .catalog
            .get(std::time::Instant::now(), || {
                crate::company::omp::model_catalog(dist_dir, &folder.path)
            })
            .await
    }

    /// `modelCatalog`: the host read, else the live catalog of the newest run.
    ///
    /// # Errors
    /// The host read's failure when no run answers; the run's refusal.
    pub async fn model_catalog(
        &self,
        folder: &Folder,
        dist_dir: &Path,
    ) -> Result<Vec<Value>, Failure> {
        let error = match self.host_catalog(folder, dist_dir).await {
            Ok(entries) => return Ok(entries),
            Err(error) => error,
        };
        let Some(run) = self.catalog_run() else {
            return Err(error);
        };
        let raw = run
            .bridge()?
            .request_model_catalog()
            .await
            .map_err(bridge_failure)?;
        let catalog: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        if catalog["sessionId"].as_str() != Some(run.session_id.as_str())
            || catalog["runEpoch"].as_i64() != Some(run.run_epoch)
        {
            return Err(Failure::new(
                "stale_company_run_epoch",
                "The model catalog belongs to a different company run; read it again from the live session.",
            ));
        }
        Ok(catalog["models"]
            .as_array()
            .into_iter()
            .flatten()
            .map(bridge_catalog_entry)
            .collect())
    }

    /// `selectLaunchProfile`: the approved profile, its model resolved against the catalog.
    async fn launch_profile(
        &self,
        folder: &Folder,
        dist_dir: &Path,
        role: &str,
    ) -> Result<(Value, String), Failure> {
        let approved = folder
            .store()
            .state()
            .settings
            .role_profiles
            .get(role)
            .map(co::to_json);
        let mut profile = approved.ok_or_else(|| {
            Failure::new(
                "role_profile_missing",
                format!("No role profile is configured for {role}."),
            )
        })?;
        let requested = profile["requestedModel"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let Ok(catalog) = self.model_catalog(folder, dist_dir).await else {
            return Ok((profile, requested));
        };
        let id = |entry: &Value| entry["id"].as_str().unwrap_or_default().to_owned();
        if catalog.iter().any(|entry| id(entry) == requested) {
            return Ok((profile, requested));
        }
        let Some((base, suffix)) = requested.rsplit_once(':').filter(|(b, _)| !b.is_empty()) else {
            return Ok((profile, requested));
        };
        let offers = catalog.iter().any(|entry| {
            id(entry) == base
                && entry["thinking"]
                    .as_array()
                    .is_some_and(|levels| levels.iter().any(|l| l == suffix))
        });
        if !offers {
            return Ok((profile, requested));
        }
        let (base, suffix) = (base.to_owned(), suffix.to_owned());
        profile["requestedModel"] = json!(base);
        profile["thinking"] = json!(suffix);
        Ok((profile, base))
    }

    /// `startRun`: binds the bridge, spawns omp in a contained PTY, waits for the authenticated
    /// hello, hands over the first turn. On any failure the run is removed and its process killed.
    ///
    /// # Errors
    /// No profile, the bridge or the spawn refused, the process exited or never authenticated,
    /// the first turn refused.
    pub async fn start(
        &self,
        folder: &Folder,
        request: StartRequest<'_>,
    ) -> Result<Arc<Run>, Failure> {
        if self.closed.load(Ordering::Acquire) {
            return Err(Failure::new(
                "company_runtime_disposed",
                "The folder is closing.",
            ));
        }
        let session = request.session;
        let role = co::wire(&session.role);
        let model_role = crate::company::chat::model_role(&role, &session.workstream_id);
        let (profile, effective_model) = self
            .launch_profile(folder, request.dist_dir, &model_role)
            .await?;
        let launch = self.launch(request.dist_dir)?;
        let namespace = PathBuf::from(folder.namespace_dir());
        let (bridge, rx, bridge_env) = bind_bridge(self.weak(), session, &role)?;
        let key = format!("{}:{}", session.id, session.run_epoch);
        let (phase, mut watcher) = watch::channel(Phase::Starting);
        let run = Arc::new(Run {
            session_id: session.id.clone(),
            run_epoch: session.run_epoch,
            role,
            key: key.clone(),
            bridge,
            effective_model,
            phase,
            state: Mutex::new(RunState {
                busy: request.first_turn.is_some(),
                native_session_id: session.native_session_id.clone(),
                ..RunState::default()
            }),
            seq: AtomicI64::new(0),
        });
        {
            // One run per session: a second start (a double submit, two reopens of one parked
            // session) never replaces a run, whose PTY key it would share.
            let mut active = lock(&self.active);
            if active.contains_key(&session.id) {
                drop(active);
                run.bridge.dispose();
                return Err(Failure::new(
                    "omp_runner_already_running",
                    format!("Phiên {} đang có một lượt chạy omp.", session.code),
                ));
            }
            active.insert(session.id.clone(), Arc::clone(&run));
        }
        tokio::spawn(pump_bridge(self.weak(), Arc::clone(&run), rx));

        let spec = spawn_spec(&SpecInput {
            folder_path: &folder.path,
            namespace: &namespace,
            session,
            resume_file: request.resume_file,
            launch: &launch,
            profile: &profile,
            bridge_env: &bridge_env,
        });
        let started = async {
            self.port().spawn(&key, &spec).await?;
            let reached = watcher
                .wait_for(|p| *p != Phase::Starting)
                .await
                .map(|p| *p);
            if !matches!(reached, Ok(Phase::Ready)) {
                return Err(Failure::new(
                    "omp_runner_exited_during_start",
                    "the OMP process exited before its run became ready",
                ));
            }
            if let Some(turn) = &request.first_turn {
                run.bridge
                    .send_prompt(&turn.to_string())
                    .await
                    .map_err(bridge_failure)?;
            }
            Ok(())
        }
        .await;
        if let Err(error) = started {
            self.discard(&run).await;
            return Err(error);
        }
        if request.persist {
            let turn = folder.coordinator.turn().await;
            if let Err(error) = record_identity(folder, &run) {
                drop(turn);
                self.discard(&run).await;
                return Err(error);
            }
            self.log_entry(
                folder,
                &run.session_id,
                run.run_epoch,
                CompanySessionLogEntryKind::State,
                "Phiên đã khởi động.",
            );
        }
        Ok(run)
    }

    /// Removes a run that never started and kills what it spawned.
    async fn discard(&self, run: &Arc<Run>) {
        run.state().stopping = true;
        // A run already forgotten has exited: its key is not killed again.
        if self.forget(run) {
            self.port().kill(&run.key).await;
        }
        run.bridge.dispose();
    }

    fn forget(&self, run: &Arc<Run>) -> bool {
        let mut active = lock(&self.active);
        if active
            .get(&run.session_id)
            .is_some_and(|r| Arc::ptr_eq(r, run))
        {
            active.remove(&run.session_id);
            drop(active);
            self.release_child_leases(run);
            return true;
        }
        false
    }

    /// `stopRun`: the run is stopped on purpose, so its exit is not a crash.
    pub async fn stop(&self, folder: &Folder, run: &Arc<Run>) {
        {
            let mut state = run.state();
            if state.stopping {
                return;
            }
            state.stopping = true;
        }
        // Forgotten first: events still buffered for the run are dropped (Node unsubscribes).
        let ours = self.forget(run);
        self.forget_viewers(folder, run, false);
        run.bridge.dispose();
        if ours {
            self.port().kill(&run.key).await;
        }
        self.log(folder).flush_written(&run.session_id).await;
    }

    /// `dispatchTurn` (callers do not hold the queue; it is taken per commit): the session is busy before the turn is handed
    /// over; a live run gets the prompt, otherwise a run starts with it (once more after parking
    /// an idle session when the PTY host is full).
    ///
    /// # Errors
    /// The commit, the start or the delivery failure.
    pub async fn dispatch(
        &self,
        folder: &Folder,
        session_id: &str,
        text: &str,
        delivery: &str,
        attachments: &[PromptAttachment],
        dist_dir: &Path,
    ) -> Result<(), Failure> {
        *lock(&self.dist_dir) = Some(dist_dir.to_path_buf());
        // Refused before the session is marked busy: nothing is sent and nothing claims it was.
        let images = attachment_images(folder, attachments)?;
        let request_id = crate::discovery::random_uuid()
            .map_err(|e| Failure::new("company_command_failed", e.to_string()))?;
        // The session and its run are read once the queue is ours: a park that held it meanwhile
        // stopped the run and recorded the session parked (Node reads its runs after the commit).
        let (busy, current) = {
            let _turn = folder.coordinator.turn().await;
            let Some(session) = folder.store().state().sessions.get(session_id).cloned() else {
                return Ok(());
            };
            let mut busy = session;
            busy.status = CompanySessionStatus::Busy;
            busy.last_used_at = co::now();
            // A run of this epoch (live, or still starting after a double submit) takes it.
            let current = self
                .of(session_id)
                .filter(|r| r.run_epoch == busy.run_epoch);
            // Busy before the commit: an idle job queued behind it must not idle the new turn.
            if let Some(run) = &current {
                run.set_busy(true);
            }
            co::commit(
                folder,
                vec![co::put("session", session_id, co::to_json(&busy))?],
            )?;
            (busy, current)
        };
        let mut prompt =
            json!({ "requestId": request_id, "text": text, "runEpoch": busy.run_epoch });
        if !delivery.is_empty() {
            prompt["delivery"] = json!(delivery);
        }
        if !images.is_empty() {
            prompt["images"] = json!(images);
        }
        match current {
            Some(run) => hand_over(&run, &prompt).await,
            None => self.start_with(folder, &busy, prompt, dist_dir).await,
        }
    }

    /// The part of `dispatch` for a session (already recorded busy) that had no run: starts one
    /// with the turn, once more after parking an idle session when the PTY host is full.
    async fn start_with(
        &self,
        folder: &Folder,
        busy: &CompanySession,
        prompt: Value,
        dist_dir: &Path,
    ) -> Result<(), Failure> {
        let start = |prompt: Value| StartRequest {
            session: busy,
            first_turn: Some(prompt),
            persist: true,
            resume_file: None,
            dist_dir,
        };
        match self.start(folder, start(prompt.clone())).await {
            Err(error) if error.code == "pty_capacity_reached" => {
                if !self.park_one_idle(folder).await {
                    return Err(error);
                }
                self.start(folder, start(prompt)).await.map(drop)
            }
            // Another start of this session registered its run first (a chat still opening): the
            // turn is that run's. Refused, it would leave the session busy with nothing running.
            Err(error) if error.code == "omp_runner_already_running" => {
                let Some(run) = self.live(&busy.id, busy.run_epoch) else {
                    return Err(error);
                };
                run.set_busy(true);
                hand_over(&run, &prompt).await
            }
            other => other.map(drop),
        }
    }

    /// `parkOneIdleSession` (callers do not hold the queue; it is taken for the commit).
    pub async fn park_one_idle(&self, folder: &Folder) -> bool {
        let candidates: Vec<CompanySession> = {
            let store = folder.store();
            let state = store.state();
            state
                .sessions
                .values()
                .filter(|s| co::wire(&s.status) == "idle" && s.active_task_id.is_none())
                .filter(|s| {
                    !state
                        .questions
                        .values()
                        .any(|q| q.session_id == s.id && co::wire(&q.status) == "pending")
                })
                .cloned()
                .collect()
        };
        for session in candidates {
            let Some(run) = self.of(&session.id) else {
                continue;
            };
            if run.busy() || folder.terminal.has_viewer(&session.id, run.epoch()) {
                continue;
            }
            self.stop(folder, &run).await;
            let mut parked = session.clone();
            parked.status = CompanySessionStatus::Parked;
            parked.last_used_at = co::now();
            let turn = folder.coordinator.turn().await;
            let committed = co::put("session", &session.id, co::to_json(&parked))
                .and_then(|c| co::commit(folder, vec![c]));
            drop(turn);
            if let Err(error) = committed {
                eprintln!(
                    "[Pixel Agents] parking {} not recorded: {}",
                    session.code, error.code
                );
            }
            self.log_entry(
                folder,
                &session.id,
                session.run_epoch,
                CompanySessionLogEntryKind::State,
                "Phiên đã đậu để nhường chỗ cho phiên khác.",
            );
            return true;
        }
        false
    }

    /// Stops every run and waits for the stops (the folder is closing); later starts are refused.
    pub async fn close(&self, folder: &Folder) {
        self.closed.store(true, Ordering::Release);
        let runs: Vec<Arc<Run>> = lock(&self.active).values().cloned().collect();
        for run in runs {
            self.stop(folder, &run).await;
        }
    }
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;

/// A bridge refusal as the command failure Node reports.
#[must_use]
pub fn bridge_failure(error: pa_os::omp_bridge::BridgeError) -> Failure {
    Failure::new(&error.code, error.message)
}

/// `buildAttachmentPayload`: every attachment as image content read from the store, or the
/// whole turn refused.
fn attachment_images(
    folder: &Folder,
    attachments: &[PromptAttachment],
) -> Result<Vec<Value>, Failure> {
    let mut images = Vec::with_capacity(attachments.len());
    for attachment in attachments {
        let mime = attachment
            .media_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let name = &attachment.file_name;
        if !IMAGE_MEDIA_TYPES.contains(&mime.as_str()) {
            return Err(Failure::new(
                "attachment_delivery_unsupported",
                format!(
                    "{name} is {}, which the native runtime cannot receive as content. Nothing was sent.",
                    attachment.media_type
                ),
            ));
        }
        if attachment.byte_length > ATTACHMENT_MAX_BYTES {
            return Err(Failure::new(
                "attachment_too_large",
                format!("{name} exceeds the {ATTACHMENT_MAX_BYTES} byte attachment ceiling."),
            ));
        }
        let page =
            folder
                .store()
                .read_artifact(&attachment.artifact_id, 0.0, ARTIFACT_PAGE_BYTES)?;
        if !page.eof {
            return Err(Failure::new(
                "attachment_too_large",
                format!("{name} does not fit the delivery page limit."),
            ));
        }
        images.push(json!({ "mimeType": mime, "data": page.data_base64 }));
    }
    Ok(images)
}

/// `buildCompanyModelCatalog` for one descriptor the bridge validated.
fn bridge_catalog_entry(model: &Value) -> Value {
    let thinking = model
        .get("thinkingLevels")
        .filter(|t| t.is_array())
        .cloned()
        .unwrap_or_else(|| json!([]));
    json!({
        "id": model["id"],
        "provider": model["provider"],
        "model": model["model"],
        "thinking": thinking,
        "acceptsImages": model["input"].as_array().is_some_and(|i| i.iter().any(|x| x == "image")),
        "credentialsConfigured": model["configured"] == json!(true),
    })
}

fn active_task(folder: &Folder, session_id: &str) -> Option<String> {
    folder
        .store()
        .state()
        .sessions
        .get(session_id)
        .and_then(|s| s.active_task_id.clone())
}

/// Gives a turn to a run that is up or still starting.
async fn hand_over(run: &Run, prompt: &Value) -> Result<(), Failure> {
    let _ = run
        .phase
        .subscribe()
        .wait_for(|p| *p != Phase::Starting)
        .await;
    run.bridge()?
        .send_prompt(&prompt.to_string())
        .await
        .map_err(bridge_failure)
}

/// `recordRunIdentity` (callers hold the queue).
fn record_identity(folder: &Folder, run: &Run) -> Result<(), Failure> {
    // A run stopped or replaced since the event no longer speaks for the session.
    let current = folder.runs.live(&run.session_id, run.run_epoch);
    if run.state().stopping || !current.is_some_and(|live| std::ptr::eq(Arc::as_ptr(&live), run)) {
        return Ok(());
    }
    let Some(session) = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .cloned()
    else {
        return Ok(());
    };
    let mut value = co::to_json(&session);
    {
        let state = run.state();
        if let Some(id) = &state.native_session_id {
            value["nativeSessionId"] = json!(id);
        }
        if let Some(path) = &state.native_session_path {
            value["nativeSessionPath"] = json!(path);
        }
        // A busy row whose turn has ended belongs to the idle write queued by that end: idling it
        // here would make that write skip the handoff, the task's lock and the waiting reviewers.
        if state.busy || session.status != CompanySessionStatus::Busy {
            value["status"] = json!(if state.busy { "busy" } else { "idle" });
        }
    }
    value["effectiveModel"] = json!(run.effective_model);
    value["lastUsedAt"] = json!(co::now());
    co::commit(folder, vec![co::put("session", &run.session_id, value)?])
}

/// The handoff text of a session going idle (`buildSessionHandoff` as `recordRunIdle` calls it).
fn idle_handoff(folder: &Folder, session: &CompanySession) -> Result<String, Failure> {
    let store = folder.store();
    let state = store.state();
    let raw = co::to_json(session);
    let contract = session
        .active_task_id
        .as_ref()
        .and_then(|t| state.tasks.get(t))
        .and_then(|t| state.contracts.get(&t.contract_id))
        .or_else(|| {
            state.contracts.values().find(|c| {
                c.tasks
                    .first()
                    .map_or(c.id.as_str(), |t| t.workstream_id.as_str())
                    == session.workstream_id
            })
        })
        .map(co::to_json);
    let tasks: Vec<Value> = state
        .tasks
        .values()
        .filter(|t| t.session_id.as_deref() == Some(session.id.as_str()))
        .map(co::to_json)
        .collect();
    let evidence: Vec<Value> = state.evidence.values().map(co::to_json).collect();
    let attempts: Vec<Value> = state
        .attempts
        .values()
        .filter(|a| a.session_id == session.id)
        .map(co::to_json)
        .collect();
    let at = co::now();
    let packet = handoff::build(&handoff::HandoffInput {
        session: &raw,
        contract: contract.as_ref(),
        tasks: tasks.iter().collect(),
        evidence: evidence.iter().collect(),
        attempts: attempts.iter().collect(),
        next_action: if session.active_task_id.is_none() {
            "Await the next instruction."
        } else {
            "Continue the assigned task."
        },
        generated_at: &at,
    })?;
    Ok(handoff::render(&packet))
}

/// `recordRunIdle` (callers hold the queue): the handoff is written, the session idles.
fn record_idle(folder: &Folder, run: &Run) -> Result<(), Failure> {
    if run.busy() || folder.runs.live(&run.session_id, run.run_epoch).is_none() {
        return Ok(());
    }
    let Some(session) = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .cloned()
    else {
        return Ok(());
    };
    if co::wire(&session.status) != "busy" || session.run_epoch != run.run_epoch {
        return Ok(());
    }
    let text = idle_handoff(folder, &session)?;
    let artifact = folder
        .store()
        .write_artifact(text.as_bytes(), "application/json")?;
    let mut idle = session;
    idle.status = CompanySessionStatus::Idle;
    idle.handoff_artifact_id = Some(artifact);
    idle.last_used_at = co::now();
    co::commit(
        folder,
        vec![co::put("session", &run.session_id, co::to_json(&idle))?],
    )?;
    folder.runs.log_entry(
        folder,
        &run.session_id,
        run.run_epoch,
        CompanySessionLogEntryKind::State,
        "Phiên đang rảnh, chờ chỉ thị tiếp theo.",
    );
    lock(&folder.runs.handoffs).insert(run.session_id.clone(), text);
    folder.runs.report_turn_ended(&run.session_id);
    // Work is finished only now the tools are quiet, so the task's lock and leases go back here,
    // from the live row (`onRunIdle`).
    if let Some(task) = &idle.active_task_id {
        folder.runs.release_task(task);
    }
    folder.runs.request_dispatch(None);
    folder.runs.drain_reviewers();
    Ok(())
}

/// `onRunExited` for a run nobody stopped (callers hold the queue).
fn record_crash(folder: &Folder, run: &Run, code: u32) -> Result<(), Failure> {
    let Some(session) = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .cloned()
    else {
        return Ok(());
    };
    if matches!(co::wire(&session.status).as_str(), "archived" | "stopped") {
        return Ok(());
    }
    let mut crashed = session;
    crashed.status = CompanySessionStatus::Crashed;
    crashed.last_used_at = co::now();
    crashed.insight = None;
    co::commit(
        folder,
        vec![co::put("session", &run.session_id, co::to_json(&crashed))?],
    )?;
    folder.runs.log_entry(
        folder,
        &run.session_id,
        run.run_epoch,
        CompanySessionLogEntryKind::State,
        &format!("Phiên đã sập (mã thoát {code})."),
    );
    Ok(())
}

fn job(run: &Arc<Run>, kind: &str, write: fn(&Folder, &Run) -> Result<(), Failure>) -> Job {
    let key = format!("{kind}:{}:{}", run.session_id, run.run_epoch);
    let run = Arc::clone(run);
    let work: Work = Box::new(move |folder| {
        Box::pin(async move {
            if let Err(error) = write(&folder, &run) {
                eprintln!(
                    "[Pixel Agents] run of {} not recorded: {}",
                    run.session_id, error.code
                );
            }
        })
    });
    Job { key, work }
}

fn text_field<'a>(event: &'a Value, key: &str) -> Option<&'a str> {
    event.get(key).and_then(Value::as_str)
}

/// `onNativeEvent`.
fn on_native_event(folder: &Folder, run: &Arc<Run>, event: &Value) {
    if run.state().stopping {
        return;
    }
    let runs = &folder.runs;
    match event["k"].as_str() {
        Some("session") => {
            {
                let mut state = run.state();
                if let Some(id) = text_field(event, "nativeSessionId") {
                    state.native_session_id = Some(id.to_owned());
                }
                if let Some(path) = text_field(event, "nativeSessionPath") {
                    state.native_session_path = Some(path.to_owned());
                }
            }
            runs.enqueue(job(run, "identity", record_identity));
        }
        Some("text") => {
            let Some(text) = text_field(event, "text") else {
                return;
            };
            if !event["seq"].is_number() {
                return;
            }
            let task_id = active_task(folder, &run.session_id);
            let mut frame = json!({ "type": "companyTextDelta", "sessionId": run.session_id, "runEpoch": run.run_epoch });
            if let Some(task) = &task_id {
                frame["taskId"] = json!(task);
            }
            frame["seq"] = event["seq"].clone();
            frame["text"] = json!(text);
            folder.coordinator.emit(&frame);
            let context = SessionLogContext {
                run_epoch: run.run_epoch,
                task_id,
            };
            runs.log(folder).text(&run.session_id, context, text);
        }
        Some("tool") => on_tool_event(folder, run, event),
        Some("usage") => on_usage_event(folder, run, event),
        Some("insight") => {
            let Some(insight) = parse_session_insight(event, &co::now()) else {
                return;
            };
            run.state().insight = Some(insight);
            runs.enqueue(job(run, "insight", record_insight));
        }
        Some("quiescent") => {
            runs.log(folder).flush(&run.session_id);
            if event["idle"] == json!(true) {
                run.set_busy(false);
                runs.enqueue(job(run, "idle", record_idle));
            }
        }
        Some("error") => {
            let code = text_field(event, "code").unwrap_or("omp_bridge_error");
            eprintln!("[Pixel Agents] OMP run {} reported {code}.", run.session_id);
            runs.log_entry(
                folder,
                &run.session_id,
                run.run_epoch,
                CompanySessionLogEntryKind::Error,
                &format!("Cầu nối OMP báo lỗi: {code}."),
            );
        }
        _ => {}
    }
}

/// `recordRunInsight` (callers hold the queue): the newest insight the run pushed, unless the
/// session moved to another epoch or already shows the same content (`observedAt` aside).
fn record_insight(folder: &Folder, run: &Run) -> Result<(), Failure> {
    let Some(insight) = run.state().insight.take() else {
        return Ok(());
    };
    let Some(session) = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .cloned()
    else {
        return Ok(());
    };
    if session.run_epoch != run.run_epoch {
        return Ok(());
    }
    let mut value = co::to_json(&session);
    let content = |v: &Value| {
        let mut v = v.clone();
        v["observedAt"] = json!("");
        v
    };
    if value["insight"].is_object() && content(&value["insight"]) == content(&insight) {
        return Ok(());
    }
    value["insight"] = insight;
    co::commit(folder, vec![co::put("session", &run.session_id, value)?])
}

/// A finite number field (`readNumber`).
fn number_field(event: &Value, key: &str) -> Option<f64> {
    event
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}

/// A token count as the wire's integer (a fractional count is truncated, a negative one is none).
#[expect(
    clippy::cast_possible_truncation,
    reason = "token counts are integers; a fraction or an out-of-range count saturates"
)]
fn count_field(event: &Value, key: &str) -> Option<i64> {
    number_field(event, key)
        .filter(|n| *n >= 0.0)
        .map(|n| n as i64)
}

/// `onUsageEvent` + `enqueueUsageCommit`: one usage record per native entry, journaled on the
/// session's usage in the order the run reported it (the folder's job queue). Node also keeps the
/// provider's context occupancy in memory; nothing reads it, so it is not kept here.
fn on_usage_event(folder: &Folder, run: &Arc<Run>, event: &Value) {
    let text = |key: &str| {
        text_field(event, key)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
    };
    let native = text("nativeSessionId").or_else(|| run.native().0);
    let (Some(native), Some(entry)) = (native, text("responseId")) else {
        return;
    };
    let (native, entry) = (native.trim().to_owned(), entry.trim().to_owned());
    if native.is_empty()
        || !folder
            .runs
            .first_usage(folder, &format!("{native} {entry}"))
    {
        return;
    }
    let session = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .cloned();
    let cost = number_field(event, "costUsd").filter(|c| *c >= 0.0);
    let mut record = json!({
        "sessionId": run.session_id, "nativeSessionId": native, "nativeEntryId": entry,
        "role": session.as_ref().map_or_else(|| run.role.clone(), |s| co::wire(&s.role)),
        "model": text("model").unwrap_or_else(|| run.effective_model.clone()),
        "provider": text("provider").unwrap_or_else(|| "unknown".to_owned()),
        "purpose": "model_usage",
        "input": count_field(event, "input").unwrap_or(0),
        "output": count_field(event, "output").unwrap_or(0),
        "cacheRead": count_field(event, "cacheRead").unwrap_or(0),
        "cacheWrite": count_field(event, "cacheWrite").unwrap_or(0),
        "timestamp": co::now(), "source": "provider",
        "availability": if cost.is_some() { "cost_reported" } else { "cost_unavailable" },
        "provenance": "own_turn", "runEpoch": run.run_epoch,
    });
    if let Some(cost) = cost {
        record["costUsd"] = json!(cost);
    }
    if let Some(task) = session.and_then(|s| s.active_task_id) {
        record["taskId"] = json!(task);
    }
    if let Some(total) = count_field(event, "totalTokens") {
        record["totalTokens"] = json!(total);
    }
    run.state().usage.push(record);
    // One write per run takes every record reported before it runs, so however many entries a
    // run reports, the queue holds one usage job for it.
    let (run, key) = (Arc::clone(run), format!("usage:{}", run.key()));
    let work: Work = Box::new(move |folder| {
        Box::pin(async move {
            let records = std::mem::take(&mut run.state().usage);
            let committed = records
                .into_iter()
                .map(|record| co::put("usage", &run.session_id, record))
                .collect::<Result<Vec<_>, _>>()
                .and_then(|changes| co::commit(&folder, changes));
            if let Err(error) = committed {
                eprintln!(
                    "[Pixel Agents] usage of {} not recorded: {}",
                    run.session_id, error.code
                );
            }
        })
    });
    folder.runs.enqueue(Job { key, work });
}

/// `onToolEvent`.
fn on_tool_event(folder: &Folder, run: &Arc<Run>, event: &Value) {
    let Some(call) = text_field(event, "toolCallId") else {
        return;
    };
    let runs = &folder.runs;
    let task_id = active_task(folder, &run.session_id);
    let entry = |name: &str, text: &str, ok: Option<bool>| {
        let mut input = SessionLogInput::new(CompanySessionLogEntryKind::Tool, run.run_epoch, text);
        input.task_id.clone_from(&task_id);
        input.tool_name = Some(name.to_owned());
        input.ok = ok;
        input
    };
    if event["phase"] == json!("start") {
        let started = text_field(event, "toolName")
            .unwrap_or("unknown")
            .to_owned();
        run.state()
            .live_tools
            .insert(call.to_owned(), started.clone());
        let skill = (started == "read")
            .then(|| text_field(event, "skill"))
            .flatten()
            .filter(|s| s.encode_utf16().count() <= SKILL_NAME_LIMIT);
        let text = skill.map_or_else(|| started.clone(), |s| format!("{SKILL_PREFIX}{s}"));
        runs.log(folder)
            .record(&run.session_id, entry(&started, &text, None));
        return;
    }
    let (name, quiet) = {
        let mut state = run.state();
        let known = state.live_tools.remove(call);
        let name = text_field(event, "toolName")
            .map(str::to_owned)
            .or(known)
            .unwrap_or_else(|| "unknown".to_owned());
        (name, state.live_tools.is_empty() && !state.busy)
    };
    if event["isError"] == json!(true) {
        runs.log(folder)
            .record(&run.session_id, entry(&name, &name, Some(false)));
    }
    if quiet {
        runs.enqueue(job(run, "idle", record_idle));
    }
}

/// Reads one run's bridge: readiness, then its events in pipe order.
async fn pump_bridge(weak: Weak<Folder>, run: Arc<Run>, mut rx: mpsc::Receiver<Delivery>) {
    while let Some(delivery) = rx.recv().await {
        match delivery {
            Delivery::Ready => advance(&run, Phase::Ready),
            Delivery::Event(text) => {
                let Some(folder) = weak.upgrade() else { break };
                if let Ok(event) = serde_json::from_str::<Value>(&text) {
                    on_native_event(&folder, &run, &event);
                }
            }
        }
    }
    advance(&run, Phase::Closed);
}

/// Moves a starting run on; an exit also ends a ready one.
fn advance(run: &Run, to: Phase) {
    run.phase.send_if_modified(|phase| {
        let moves = *phase == Phase::Starting || (to == Phase::Exited && *phase == Phase::Ready);
        if moves {
            *phase = to;
        }
        moves
    });
}

/// Reads the folder's PTY output and exits.
async fn pump_port(weak: Weak<Folder>, mut rx: mpsc::Receiver<PortEvent>) {
    while let Some(event) = rx.recv().await {
        let Some(folder) = weak.upgrade() else { break };
        let key = match &event {
            PortEvent::Data { key, .. } | PortEvent::Exit { key, .. } => key.clone(),
        };
        let run = lock(&folder.runs.active)
            .values()
            .find(|r| r.key == key)
            .cloned();
        let Some(run) = run else { continue };
        match event {
            PortEvent::Data { data, .. } => {
                folder.coordinator.emit(&json!({
                    "type": "terminalData", "sessionId": run.session_id, "runEpoch": run.run_epoch,
                    "seq": run.next_seq(), "data": data,
                }));
            }
            PortEvent::Exit { code, .. } => on_exit(&folder, &run, code),
        }
    }
}

/// The PTY's process exited: `terminalClosed`, then `onRunExited`.
fn on_exit(folder: &Folder, run: &Arc<Run>, code: u32) {
    folder.coordinator.emit(&json!({
        "type": "terminalClosed", "sessionId": run.session_id, "runEpoch": run.run_epoch,
        "seq": run.next_seq(), "reason": format!("the native process exited with code {code}"),
    }));
    advance(run, Phase::Exited);
    let runs = &folder.runs;
    let forgotten = runs.forget(run);
    runs.forget_viewers(folder, run, true);
    if !forgotten {
        return;
    }
    runs.log(folder).flush(&run.session_id);
    run.bridge.dispose();
    if run.state().stopping {
        return;
    }
    let crashed = Arc::clone(run);
    let key = format!("crash:{}:{}", run.session_id, run.run_epoch);
    let work: Work = Box::new(move |folder| {
        Box::pin(async move {
            if let Err(error) = record_crash(&folder, &crashed, code) {
                eprintln!(
                    "[Pixel Agents] exit of {} not recorded: {}",
                    crashed.session_id, error.code
                );
            }
        })
    });
    runs.enqueue(Job { key, work });
}
