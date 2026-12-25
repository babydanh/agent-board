//! The work-items ports a folder's instance serves (Node's `startWorkItems` wiring,
//! `workItemWiring.ts`): herdr, the ledger and the runs from the required slices in process; the
//! coordinator, the judge and the runtime limits from Node by reverse calls (B, with the reverse
//! replica on the answers that may change it); files, git and the clock from the host.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use pa_domain::company::work_items::catalog::{
    AgentCatalogOptions, list_folder_repos, load_agent_catalog,
};
use pa_domain::company::work_items::model::{ParsedWorkItems, WorkItemsFile};
use pa_domain::company::work_items::store::{
    WORK_ITEMS_FILE_NAME, corrupt_file_name, parse_work_items_text, work_items_file_text,
};
use pa_domain::company::work_items::worktree::{
    CommandPlan, CommandResult, CreateSquadWorktree, RemoveSquadWorktree, RemoveWorktreeOptions,
    SquadWorktree, SquadWorktreeOptions, Step, WorktreeRemoval, find_on_path,
};
use pa_protocol::messages::{CompanyRole, LedgerOverlapScan};
use pa_rpc::{BoxFuture, Hub, RpcError};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use super::fs_sources::{FsAgentFileSource, FsRepoScanSource};
use super::instance::StartInput;
use super::ports::{
    Abort, AgentStart, CancelTimer, Catalog, PaneView, PortError, Ports, RosterView, RunKind,
    SessionView, SleepingPane,
};
use super::publish::Publisher;
use super::service::WorkItemService;
use super::{Deps, NAME, lock, mcp, reply};
use crate::runners::{RunKind as RunnerKind, ViewSink};
use crate::slices::{ReplicaCell, call_node_with_replica};

/// Screen lines read when a pane's result is taken (`RESULT_SCREEN_LINES`).
const RESULT_SCREEN_LINES: u64 = 40;
/// Reverse calls Node answers at once (limits, prepare hooks).
const QUICK_CALL: Duration = Duration::from_secs(60);
/// Reverse calls that may open or resume an omp session (pipe loss ends them before this).
const SESSION_CALL: Duration = Duration::from_mins(15);
/// A judge turn has no deadline of its own in Node; this is only the backstop.
const JUDGE_CALL: Duration = Duration::from_hours(6);
/// Longest error detail kept on a run that could not start (`RUN_ERROR_DETAIL_MAX_CHARS`).
const RUN_ERROR_DETAIL_MAX_CHARS: usize = 300;
/// Settle frames kept for the resync, per folder: below the 512 settles Node's squad remembers
/// (`SETTLE_MEMORY_MAX`), so a frame heard twice still counts once there.
const SETTLED_KEPT: usize = 256;
/// Largest output kept of a command (`execFile`'s `maxBuffer`).
const COMMAND_OUTPUT_MAX_BYTES: usize = 1024 * 1024;

/// The coordinator's state Node pushes (design §12b.2 RR).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NodeReplica {
    #[serde(default)]
    sessions: Vec<NodeSession>,
    #[serde(default)]
    compact_proposals: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeSession {
    id: String,
    /// The short code and the name the squad's team shows (task 3.8; absent from older stubs).
    #[serde(default)]
    code: String,
    #[serde(default)]
    name: String,
    status: String,
    role: String,
    cwd: Option<String>,
    session_file: Option<String>,
}

/// One file written at a time per path in this process (Node's write chain is per service).
fn file_lock(path: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let mut all = lock(LOCKS.get_or_init(Mutex::default));
    Arc::clone(all.entry(path.to_path_buf()).or_default())
}

fn home_dir() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// The runs this instance started, and the one listener the service set.
#[derive(Default)]
struct Runs {
    views: HashMap<(RunKind, String), Value>,
    listener: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// The ports of one folder's instance.
pub(super) struct RealPorts {
    this: Weak<Self>,
    hub: Hub,
    deps: Deps,
    generation: u64,
    dir: PathBuf,
    workspace: String,
    herdr_linked: bool,
    prepare: bool,
    replica: ReplicaCell<NodeReplica>,
    version: AtomicU64,
    /// Where the folder's state goes out, deduplicated and spaced.
    outgoing: Publisher,
    service: Mutex<Weak<WorkItemService>>,
    runs: Mutex<Runs>,
    run_views: mpsc::UnboundedSender<(RunKind, Value)>,
    claude_status: Mutex<Value>,
    /// The last settle seq and the newest settle frames (`SETTLED_KEPT`), for the resync.
    settled: Mutex<(u64, std::collections::VecDeque<(u64, Value)>)>,
    /// Settle frames in seq order, to the one task that puts them on the wire.
    settle_queue: mpsc::UnboundedSender<Value>,
    /// Callbacks a timer fired while no peer of this generation was connected, and passes skipped.
    parked: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    missed: AtomicBool,
    disposed: AtomicBool,
    next_call: AtomicU64,
    /// Bumped at each resync of this folder and at dispose: reverse calls whose outcome a dropped
    /// pipe left unknown wait on it to be sent again.
    resumed: watch::Sender<u64>,
    /// The squad of this folder in process (task 3.8). A leaf lock: nothing is called under it.
    squad: Mutex<SquadHooks>,
}

/// What the folder's squad hears of its work items, and the compact proposals it reports.
#[derive(Default)]
struct SquadHooks {
    listeners: Vec<mpsc::UnboundedSender<WorkItemsEvent>>,
    compact: std::collections::HashSet<String>,
}

impl RealPorts {
    pub(super) fn new(
        hub: Hub,
        deps: Deps,
        generation: u64,
        dir: &str,
        input: &StartInput,
    ) -> Arc<Self> {
        let (run_views, mut views) = mpsc::unbounded_channel::<(RunKind, Value)>();
        let (settle_queue, settles) = mpsc::unbounded_channel::<Value>();
        tokio::spawn(send_settles(hub.clone(), generation, settles));
        let out = hub.clone();
        let outgoing = Publisher::new(move |state| out.notify(&format!("{NAME}.state"), &state));
        let ports = Arc::new_cyclic(|this| Self {
            this: this.clone(),
            hub,
            deps,
            generation,
            dir: PathBuf::from(dir),
            workspace: input.workspace_path.clone(),
            herdr_linked: input.herdr,
            prepare: input.prepare_worktree,
            replica: ReplicaCell::default(),
            version: AtomicU64::new(0),
            outgoing,
            service: Mutex::new(Weak::new()),
            runs: Mutex::default(),
            run_views,
            claude_status: Mutex::new(json!({ "state": "unknown" })),
            settled: Mutex::default(),
            settle_queue,
            parked: Mutex::default(),
            missed: AtomicBool::new(false),
            disposed: AtomicBool::new(false),
            next_call: AtomicU64::new(0),
            resumed: watch::Sender::new(0),
            squad: Mutex::default(),
        });
        // Run views arrive under the runner's lock: they are applied and announced here instead.
        let weak = Arc::downgrade(&ports);
        tokio::spawn(async move {
            while let Some((kind, view)) = views.recv().await {
                let Some(ports) = weak.upgrade() else { break };
                ports.hear_run(kind, view);
            }
        });
        ports
    }

    /// The service the herdr roster and parked timers wake.
    pub(super) fn bind(self: &Arc<Self>, service: Weak<WorkItemService>) {
        *lock(&self.service) = service;
        if !self.herdr_linked {
            return;
        }
        let Some(herdr) = self.deps.herdr.as_ref() else {
            return;
        };
        let mut changes = herdr.link().subscribe();
        let weak = Arc::downgrade(self);
        // Node's `options.herdr?.onAgents(() => service.scheduleReconcile())`.
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                let Some(ports) = weak.upgrade() else { break };
                if ports.disposed.load(Ordering::SeqCst) {
                    break;
                }
                let service = lock(&ports.service).upgrade();
                if let Some(service) = service {
                    ports.trigger(&service);
                }
            }
        });
    }

    pub(super) fn apply_replica(&self, generation: u64, replica: &Value) {
        let Some(version) = replica["version"].as_u64() else {
            return;
        };
        if let Ok(value) = serde_json::from_value::<NodeReplica>(replica.clone()) {
            self.replica.apply(generation, version, value);
        }
    }

    /// The newest settle frames `{seq, item}`, oldest first: the resync answer carries them, so a
    /// frame the pipe lost is heard again (Node's settle listeners count a repeat once).
    /// Only the frames after `after` (the newest seq Node heard in a row), oldest first, as many as
    /// fit `budget` bytes (one at least); the flag says more are kept.
    pub(super) fn settled_frames(&self, after: u64, budget: usize) -> (Value, bool) {
        let settled = lock(&self.settled);
        let mut frames = Vec::new();
        let mut bytes = 0usize;
        for (seq, item) in settled.1.iter().filter(|(seq, _)| *seq > after) {
            let frame = json!({ "seq": seq, "item": item });
            let size = serde_json::to_string(&frame).map_or(0, |text| text.len());
            if !frames.is_empty() && bytes.saturating_add(size) > budget {
                return (Value::Array(frames), true);
            }
            bytes = bytes.saturating_add(size);
            frames.push(frame);
        }
        (Value::Array(frames), false)
    }

    /// The seq of the oldest settle frame kept: Node stops waiting for the ones before it.
    pub(super) fn settled_oldest(&self) -> Option<u64> {
        lock(&self.settled).1.front().map(|(seq, _)| *seq)
    }

    pub(super) fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }

    fn connected(&self) -> bool {
        self.hub.generation() == Some(self.generation)
    }

    /// A pass now, or at the resync when no peer of this generation is connected.
    pub(super) fn trigger(&self, service: &Arc<WorkItemService>) {
        if self.connected() {
            service.schedule_reconcile();
        } else {
            self.missed.store(true, Ordering::SeqCst);
        }
    }

    /// After a reconnect: the timers that fired meanwhile run, then a pass that was skipped.
    pub(super) fn resume(&self, service: &Arc<WorkItemService>) {
        let parked = std::mem::take(&mut *lock(&self.parked));
        for run in parked {
            run();
        }
        if self.missed.swap(false, Ordering::SeqCst) {
            service.schedule_reconcile();
        }
        self.outgoing.forget();
        self.resumed.send_modify(|n| *n += 1);
    }

    /// Node's dispose dropped the herdr subscription and the run listener.
    pub(super) fn dispose(&self) {
        self.disposed.store(true, Ordering::SeqCst);
        lock(&self.parked).clear();
        lock(&self.runs).listener = None;
        self.resumed.send_modify(|n| *n += 1);
    }

    fn namespace_dir(&self) -> String {
        self.dir.to_string_lossy().into_owned()
    }

    fn node_session(&self, id: &str) -> Option<NodeSession> {
        let replica = self.replica.get()?;
        replica
            .sessions
            .iter()
            .find(|session| session.id == id)
            .map(|session| NodeSession {
                id: session.id.clone(),
                code: session.code.clone(),
                name: session.name.clone(),
                status: session.status.clone(),
                role: session.role.clone(),
                cwd: session.cwd.clone(),
                session_file: session.session_file.clone(),
            })
    }

    /// A reverse call of this instance's generation; another generation's peer never sees it.
    ///
    /// A dropped pipe leaves its outcome unknown (Node may have done it), so it is not an answer:
    /// the call waits for this folder's resync and is sent again with the same params, `key`
    /// included (Node answers a key it already ran with that run's result), until `timeout` from
    /// when the call was made (a wait for the pipe counts). Each send carries `keepMs`, how long
    /// the key may still be sent again, so Node keeps its answer that long. The instance's dispose
    /// ends the wait (a judge cancel still goes out): a call Node got at least once then ends with
    /// `PortError::outcome_unknown`, one never sent as disconnected.
    fn call_node(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        reply: Reply,
    ) -> BoxFuture<Result<Value, PortError>> {
        self.self_arc().call_again(method, params, timeout, reply)
    }

    /// `call_node` for a call that changes Node state: it carries a key of its own.
    fn call_node_keyed(
        &self,
        method: &str,
        mut params: Value,
        timeout: Duration,
        reply: Reply,
    ) -> BoxFuture<Result<Value, PortError>> {
        let n = self.next_call.fetch_add(1, Ordering::SeqCst) + 1;
        params["key"] = json!(format!("{method}-{n}"));
        self.call_node(method, params, timeout, reply)
    }

    fn call_again(
        self: Arc<Self>,
        method: &str,
        mut params: Value,
        timeout: Duration,
        reply: Reply,
    ) -> BoxFuture<Result<Value, PortError>> {
        params["namespaceDir"] = json!(self.namespace_dir());
        let method = format!("{NAME}.{method}");
        let deadline = tokio::time::Instant::now() + timeout;
        Box::pin(async move {
            let mut sent = false;
            loop {
                let mut resumed = self.resumed.subscribe();
                if reply != Reply::Cancel && self.disposed.load(Ordering::SeqCst) {
                    return Err(if sent {
                        PortError::outcome_unknown()
                    } else {
                        port_error(&RpcError::Disconnected)
                    });
                }
                if self.connected() {
                    // Never more than the whole wait: clocks of two cores may disagree.
                    let left = deadline
                        .saturating_duration_since(tokio::time::Instant::now())
                        .min(timeout);
                    if left.is_zero() {
                        return Err(port_error(&RpcError::Timeout(timeout)));
                    }
                    let mut params = params.clone();
                    params["keepMs"] = json!(u64::try_from(left.as_millis()).unwrap_or(u64::MAX));
                    sent = true;
                    let answer = match reply {
                        Reply::WithReplica => {
                            call_node_with_replica(&self.hub, &method, params, left, &self.replica)
                                .await
                        }
                        Reply::Plain | Reply::Cancel => self.hub.call(&method, params, left).await,
                    };
                    match answer {
                        Err(RpcError::Disconnected | RpcError::NotConnected) => {}
                        other => return other.map_err(|error| port_error(&error)),
                    }
                }
                tokio::select! {
                    _ = resumed.changed() => {}
                    () = tokio::time::sleep_until(deadline) => {
                        return Err(port_error(&RpcError::Timeout(timeout)));
                    }
                }
            }
        })
    }

    fn hear_run(&self, kind: RunKind, view: Value) {
        let listener = {
            let mut runs = lock(&self.runs);
            let Some(entry) = runs
                .views
                .get_mut(&(kind, view["runId"].as_str().unwrap_or_default().to_owned()))
            else {
                return;
            };
            // An ended run stays as it ended (Node's `end` is final), also against a local kill.
            if entry["state"] != "running" {
                return;
            }
            *entry = view;
            runs.listener.clone()
        };
        if let Some(listener) = listener {
            listener();
        }
    }

    fn set_run(&self, kind: RunKind, run_id: &str, change: impl FnOnce(&mut Value)) {
        let listener = {
            let mut runs = lock(&self.runs);
            let Some(view) = runs.views.get_mut(&(kind, run_id.to_owned())) else {
                return;
            };
            if view["state"] != "running" {
                return;
            }
            change(view);
            runs.listener.clone()
        };
        if let Some(listener) = listener {
            listener();
        }
    }

    fn mcp_config(&self) -> Value {
        self.deps
            .runners
            .as_ref()
            .and_then(|runners| runners.mcp_config())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null)
    }

    fn herdr_roster(&self) -> Option<pa_protocol::messages::HerdrAgentsMessage> {
        if !self.herdr_linked {
            return None;
        }
        Some(self.deps.herdr.as_ref()?.link().roster())
    }

    /// Runs a worktree step machine, executing each command plan it asks for.
    async fn drive<T>(
        &self,
        mut step: impl FnMut(Option<&CommandResult>) -> Step<Result<T, String>>,
    ) -> Result<T, PortError> {
        let mut last: Option<CommandResult> = None;
        loop {
            match step(last.as_ref()) {
                Step::Done(done) => return done.map_err(PortError::new),
                Step::Run(plan) => last = Some(run_command(plan).await),
            }
        }
    }
}

/// Puts one folder's settle frames on the wire one after the other, in seq order (each waits for
/// the lossless budget before the next is queued). A frame without a peer of `generation`, or one
/// the peer did not take, is read again from `settled_frames` at the resync. Ends with the ports.
async fn send_settles(hub: Hub, generation: u64, mut frames: mpsc::UnboundedReceiver<Value>) {
    let method = format!("{NAME}.itemSettled");
    while let Some(frame) = frames.recv().await {
        if hub.generation() == Some(generation) {
            let _ = hub.notify_lossless(&method, &frame, None).await;
        }
    }
}

/// How a reverse call is answered, and whether it outlives the instance's dispose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reply {
    /// `{result, replica}`: the replica lands before `result` is used.
    WithReplica,
    /// The answer as Node gave it.
    Plain,
    /// A judge cancel: still sent after the dispose that caused it.
    Cancel,
}

fn port_error(error: &RpcError) -> PortError {
    match error {
        RpcError::Service { code, message, .. } => PortError {
            message: message.clone(),
            code: code.clone(),
        },
        other => PortError::new(other.to_string()),
    }
}

fn clip(text: &str, max_chars: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= max_chars {
        return text.to_owned();
    }
    let kept = String::from_utf16_lossy(&units[..max_chars.saturating_sub(1)]);
    format!("{kept}…")
}

/// Runs one command with argv as Node's `runCommand` does (`execFile`, `windowsHide`, `maxBuffer`):
/// each stream is read as it comes, and one past `COMMAND_OUTPUT_MAX_BYTES` kills the command,
/// which then fails with Node's `<stream> maxBuffer length exceeded` (CWE-400: a `gh api` answer
/// is never held whole in memory).
async fn run_command(plan: CommandPlan) -> CommandResult {
    let mut command = tokio::process::Command::new(&plan.file);
    command
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW, as Node's `windowsHide`.
        command.creation_flags(0x0800_0000);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return CommandResult {
                code: 1,
                stdout: String::new(),
                stderr: if error.kind() == std::io::ErrorKind::NotFound {
                    format!("spawn {} ENOENT", plan.file)
                } else {
                    error.to_string()
                },
            };
        }
    };
    let captured = tokio::time::timeout(
        Duration::from_millis(plan.timeout_ms.max(1)),
        capture(&mut child),
    )
    .await;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    match captured {
        Err(_) => {
            let _ = child.start_kill();
            CommandResult {
                code: 1,
                stdout: String::new(),
                stderr: format!("Command failed: {} (timed out)", plan.file),
            }
        }
        Ok(Captured {
            stdout,
            stderr,
            end: End::Overflow(stream),
        }) => {
            let _ = child.start_kill();
            let stderr = text(&stderr);
            CommandResult {
                code: 1,
                stdout: text(&stdout),
                stderr: if stderr.is_empty() {
                    format!("{stream} maxBuffer length exceeded")
                } else {
                    stderr
                },
            }
        }
        Ok(Captured {
            stdout,
            stderr,
            end: End::Exited(code),
        }) => {
            let stderr = text(&stderr);
            CommandResult {
                code,
                stdout: text(&stdout),
                stderr: if code != 0 && stderr.is_empty() {
                    format!("Command failed: {} {}", plan.file, plan.args.join(" "))
                } else {
                    stderr
                },
            }
        }
    }
}

/// How a captured command ended.
enum End {
    Exited(i32),
    /// This stream passed the cap; the command still runs.
    Overflow(&'static str),
}

struct Captured {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    end: End,
}

/// Reads both streams of `child` as they come, at most `COMMAND_OUTPUT_MAX_BYTES` each, then waits
/// for its exit (not when a stream passed the cap).
async fn capture(child: &mut tokio::process::Child) -> Captured {
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let (mut out_buf, mut err_buf) = (vec![0u8; 16 * 1024], vec![0u8; 16 * 1024]);
    while out.is_some() || err.is_some() {
        tokio::select! {
            read = read_some(&mut out, &mut out_buf), if out.is_some() => {
                if read == 0 {
                    out = None;
                } else if keep(&mut stdout, &out_buf[..read]) {
                    return Captured { stdout, stderr, end: End::Overflow("stdout") };
                }
            }
            read = read_some(&mut err, &mut err_buf), if err.is_some() => {
                if read == 0 {
                    err = None;
                } else if keep(&mut stderr, &err_buf[..read]) {
                    return Captured { stdout, stderr, end: End::Overflow("stderr") };
                }
            }
        }
    }
    let code = child
        .wait()
        .await
        .ok()
        .and_then(|status| status.code())
        .unwrap_or(1);
    Captured {
        stdout,
        stderr,
        end: End::Exited(code),
    }
}

/// One read; 0 at the end of the stream or on a read error.
async fn read_some<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut Option<R>,
    buf: &mut [u8],
) -> usize {
    match reader.as_mut() {
        Some(reader) => tokio::io::AsyncReadExt::read(reader, buf)
            .await
            .unwrap_or(0),
        None => 0,
    }
}

/// Appends `chunk` up to the cap; true when the stream went past it.
fn keep(kept: &mut Vec<u8>, chunk: &[u8]) -> bool {
    let room = COMMAND_OUTPUT_MAX_BYTES.saturating_sub(kept.len());
    kept.extend_from_slice(&chunk[..chunk.len().min(room)]);
    chunk.len() > room
}

fn git_wt() -> Option<String> {
    let path = std::env::var("PATH").ok();
    find_on_path("git-wt", path.as_deref(), |candidate| {
        Path::new(candidate).is_file()
    })
}

/// Free memory in bytes (Node's `os.freemem()`); `u64::MAX` when it cannot be read.
#[cfg_attr(windows, expect(unsafe_code, reason = "Win32 GlobalMemoryStatusEx"))]
#[must_use]
pub fn free_memory_bytes() -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).unwrap_or(0),
            ..Default::default()
        };
        // SAFETY: `status` is a valid MEMORYSTATUSEX whose dwLength names its size.
        if unsafe { GlobalMemoryStatusEx(&raw mut status) } != 0 {
            return status.ullAvailPhys;
        }
        u64::MAX
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("MemAvailable:"))
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|kb| kb.parse::<u64>().ok())
            })
            .map_or(u64::MAX, |kb| kb * 1024)
    }
}

/// Free disk bytes for the caller on the filesystem holding `path` (Node's `statfs` `bavail * bsize`).
#[cfg_attr(windows, expect(unsafe_code, reason = "Win32 GetDiskFreeSpaceExW"))]
fn free_disk_bytes(path: &str) -> Result<u64, String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut available = 0u64;
        // SAFETY: `wide` is NUL-terminated; the out pointer is a valid u64; the others may be null.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &raw mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(format!(
                "statfs {path} failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(available)
    }
    #[cfg(not(windows))]
    {
        let output = std::process::Command::new("df")
            .args(["-Pk", path])
            .output()
            .map_err(|error| error.to_string())?;
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines()
            .nth(1)
            .and_then(|line| line.split_whitespace().nth(3))
            .and_then(|kb| kb.parse::<u64>().ok())
            .map(|kb| kb * 1024)
            .ok_or_else(|| format!("statfs {path} failed"))
    }
}

/// Base names of the `.md` files in `.claude/agents` of the home and the folder (`loadClaudeAgentNames`).
fn claude_agent_names(home: &Path, folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = [home, folder]
        .iter()
        .filter_map(|root| std::fs::read_dir(root.join(".claude").join("agents")).ok())
        .flat_map(|entries| entries.filter_map(Result::ok))
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".md"))
                .map(str::to_owned)
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The run's params on the runners wire, from Node's start input (limits as `String(n)`).
fn run_params(kind: RunKind, run_id: &str, input: &Value) -> Value {
    let mut params = input.clone();
    params["runId"] = json!(run_id);
    if kind == RunKind::Claude {
        for field in ["maxTurns", "maxBudgetUsd"] {
            let text = match &input[field] {
                Value::Number(number) => number.to_string(),
                Value::String(text) => text.clone(),
                _ => String::new(),
            };
            params[field] = json!(text);
        }
    }
    params
}

/// A run's view before the runner's first one (the stub's `initial`).
fn initial_view(kind: RunKind, run_id: &str, input: &Value) -> Value {
    match kind {
        RunKind::Claude => {
            json!({ "runId": run_id, "state": "running", "sessionId": input["sessionId"], "started": false })
        }
        RunKind::Agy => {
            let mut view = json!({ "runId": run_id, "state": "running", "started": false });
            if let Some(id) = input["conversationId"].as_str() {
                view["conversationId"] = json!(id);
            }
            view
        }
    }
}

/// A herdr failure as the port error Node would have caught (message and code kept).
fn herdr_error(error: crate::herdr::HerdrError) -> PortError {
    PortError {
        code: Some(error.code.as_str().to_owned()),
        message: error.message,
    }
}

fn runner_kind(kind: RunKind) -> RunnerKind {
    match kind {
        RunKind::Claude => RunnerKind::Claude,
        RunKind::Agy => RunnerKind::Agy,
    }
}

impl Ports for RealPorts {
    fn panes(&self) -> RosterView {
        let Some(roster) = self.herdr_roster() else {
            return RosterView::default();
        };
        RosterView {
            available: roster.available,
            panes: roster
                .agents
                .iter()
                .map(|agent| PaneView {
                    pane_id: agent.pane_id.clone(),
                    status: agent.status,
                    cwd: agent.cwd.clone(),
                    workspace_id: Some(agent.workspace_id.clone()),
                    kind: Some(agent.kind.clone()),
                })
                .collect(),
        }
    }

    fn prompt(&self, pane_id: &str, text: &str) -> BoxFuture<Result<(), PortError>> {
        let link = self
            .deps
            .herdr
            .as_ref()
            .filter(|_| self.herdr_linked)
            .map(|herdr| Arc::clone(herdr.link()));
        let (pane_id, text) = (pane_id.to_owned(), text.to_owned());
        Box::pin(async move {
            let link = link.ok_or_else(|| PortError::new("herdr is not linked"))?;
            link.prompt(&pane_id, &text).await.map_err(herdr_error)?;
            // Claude Code folds a long paste into "[Pasted text]" and waits for one more Enter to send it.
            let claude = link
                .roster()
                .agents
                .iter()
                .any(|agent| agent.pane_id == pane_id && agent.kind == "claude");
            if claude {
                link.keys(&pane_id, vec!["enter".to_owned()])
                    .await
                    .map_err(herdr_error)?;
            }
            Ok(())
        })
    }

    fn screen_text(&self, pane_id: &str) -> BoxFuture<Result<String, PortError>> {
        let link = self
            .deps
            .herdr
            .as_ref()
            .filter(|_| self.herdr_linked)
            .map(|herdr| Arc::clone(herdr.link()));
        let pane_id = pane_id.to_owned();
        Box::pin(async move {
            let link = link.ok_or_else(|| PortError::new("herdr is not linked"))?;
            let read = link
                .read(&pane_id, RESULT_SCREEN_LINES)
                .await
                .map_err(herdr_error)?;
            Ok(read["text"].as_str().unwrap_or_default().to_owned())
        })
    }

    fn pane_last_reply(&self, pane_id: &str) -> BoxFuture<Option<String>> {
        let agent = self.herdr_roster().and_then(|roster| {
            roster
                .agents
                .into_iter()
                .find(|agent| agent.pane_id == pane_id)
        });
        Box::pin(async move {
            let agent = agent?;
            let projects = home_dir().join(".claude").join("projects");
            tokio::task::spawn_blocking(move || {
                reply::last_agent_reply(
                    &agent.kind,
                    agent.session_file.as_deref(),
                    agent.session_id.as_deref(),
                    &projects,
                )
            })
            .await
            .ok()
            .flatten()
        })
    }

    fn sleeping(&self) -> Vec<SleepingPane> {
        let Some(roster) = self.deps.herdr.as_ref().map(|herdr| herdr.link().roster()) else {
            return Vec::new();
        };
        roster
            .sleeping
            .iter()
            .map(|session| SleepingPane {
                pane_id: session.pane_id.clone(),
                cwd: session.cwd.clone(),
            })
            .collect()
    }

    fn start_agent(&self, input: AgentStart) -> Option<BoxFuture<Result<String, PortError>>> {
        let link = self
            .deps
            .herdr
            .as_ref()
            .filter(|_| self.herdr_linked)
            .map(|herdr| Arc::clone(herdr.link()))?;
        Some(Box::pin(async move {
            link.start_agent(crate::herdr::HerdrAgentStart {
                cwd: input.cwd,
                kind: input.kind,
                name: input.name,
                args: input.args,
                prompt: None,
            })
            .await
            .map_err(herdr_error)
        }))
    }

    fn sessions(&self) -> Vec<SessionView> {
        self.replica.get().map_or_default(|replica| {
            replica
                .sessions
                .iter()
                .map(|session| SessionView {
                    id: session.id.clone(),
                    status: session.status.clone(),
                    role: session.role.clone(),
                    cwd: session.cwd.clone(),
                })
                .collect()
        })
    }

    fn submit(
        &self,
        session_id: &str,
        text: &str,
        mode: &str,
        request_id: &str,
    ) -> BoxFuture<Result<(), PortError>> {
        let call = self.call_node_keyed(
            "submit",
            json!({ "sessionId": session_id, "text": text, "mode": mode, "requestId": request_id }),
            SESSION_CALL,
            Reply::WithReplica,
        );
        Box::pin(async move { call.await.map(drop) })
    }

    fn open_chat(
        &self,
        cwd: &str,
        role: CompanyRole,
        workstream_key: &str,
    ) -> BoxFuture<Result<String, PortError>> {
        let call = self.call_node_keyed(
            "openChat",
            json!({ "cwd": cwd, "role": role, "workstreamKey": workstream_key }),
            SESSION_CALL,
            Reply::WithReplica,
        );
        Box::pin(async move {
            let id = call.await?;
            id.as_str()
                .map(str::to_owned)
                .ok_or_else(|| PortError::new("openChat answered no session id"))
        })
    }

    fn wake(&self, session_id: &str) -> BoxFuture<Result<(), PortError>> {
        let call = self.call_node_keyed(
            "wake",
            json!({ "sessionId": session_id }),
            SESSION_CALL,
            Reply::WithReplica,
        );
        Box::pin(async move { call.await.map(drop) })
    }

    fn park(&self, session_id: &str) -> BoxFuture<Result<bool, PortError>> {
        let call = self.call_node_keyed(
            "park",
            json!({ "sessionId": session_id }),
            SESSION_CALL,
            Reply::WithReplica,
        );
        Box::pin(async move { Ok(call.await?.as_bool().unwrap_or(false)) })
    }

    fn session_last_reply(&self, session_id: &str) -> BoxFuture<Option<String>> {
        let file = self
            .node_session(session_id)
            .and_then(|session| session.session_file);
        Box::pin(async move {
            let file = file?;
            tokio::task::spawn_blocking(move || reply::last_assistant_text(Path::new(&file)))
                .await
                .ok()
                .flatten()
        })
    }

    fn load(&self) -> BoxFuture<Result<ParsedWorkItems, PortError>> {
        let dir = self.dir.clone();
        Box::pin(async move {
            let path = dir.join(WORK_ITEMS_FILE_NAME);
            let text = match tokio::fs::read_to_string(&path).await {
                Ok(text) => Some(text),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(PortError::new(error.to_string())),
            };
            let parsed = parse_work_items_text(text.as_deref());
            if parsed.corrupt {
                // Moved aside first, so the next save cannot overwrite what the user may inspect.
                let aside = dir.join(corrupt_file_name(
                    WORK_ITEMS_FILE_NAME,
                    chrono::Utc::now().timestamp_millis(),
                ));
                tokio::fs::rename(&path, aside)
                    .await
                    .map_err(|error| PortError::new(error.to_string()))?;
            }
            Ok(parsed)
        })
    }

    fn save(&self, file: WorkItemsFile) -> BoxFuture<Result<(), PortError>> {
        let dir = self.dir.clone();
        Box::pin(async move {
            let path = dir.join(WORK_ITEMS_FILE_NAME);
            let guard = file_lock(&path);
            let _held = guard.lock().await;
            let text = work_items_file_text(&file);
            // A temp name only Rust writes, so it never meets Node's `work-items.json.tmp`.
            let tmp = dir.join(format!("{WORK_ITEMS_FILE_NAME}.rust.tmp"));
            let write = async {
                tokio::fs::create_dir_all(&dir).await?;
                let mut handle = tokio::fs::File::create(&tmp).await?;
                tokio::io::AsyncWriteExt::write_all(&mut handle, text.as_bytes()).await?;
                handle.sync_all().await?;
                drop(handle);
                tokio::fs::rename(&tmp, &path).await
            };
            write
                .await
                .map_err(|error| PortError::new(error.to_string()))
        })
    }

    fn create_worktree(
        &self,
        repo: &str,
        short_id: &str,
    ) -> BoxFuture<Result<SquadWorktree, PortError>> {
        let ports = self.self_arc();
        let mut machine = CreateSquadWorktree::new(SquadWorktreeOptions {
            repo: repo.to_owned(),
            folder_root: self.workspace.clone(),
            short_id: short_id.to_owned(),
            git_wt: git_wt(),
        });
        Box::pin(async move { ports.drive(|last| machine.step(last)).await })
    }

    fn remove_worktree(
        &self,
        repo: &str,
        worktree: &SquadWorktree,
    ) -> BoxFuture<Result<WorktreeRemoval, PortError>> {
        let ports = self.self_arc();
        let mut machine = RemoveSquadWorktree::new(RemoveWorktreeOptions {
            repo: repo.to_owned(),
            worktree: worktree.clone(),
            git_wt: git_wt(),
        });
        Box::pin(async move { ports.drive(|last| machine.step(last)).await })
    }

    fn worktree_exists(&self, worktree: &SquadWorktree) -> bool {
        Path::new(&worktree.path).exists()
    }

    fn prepare_worktree(
        &self,
        folder: &str,
        repo: &str,
        worktree: &str,
    ) -> Option<BoxFuture<Result<(), PortError>>> {
        if !self.prepare {
            return None;
        }
        let call = self.call_node_keyed(
            "prepareWorktree",
            json!({ "folder": folder, "repo": repo, "worktree": worktree }),
            SESSION_CALL,
            Reply::Plain,
        );
        Some(Box::pin(async move { call.await.map(drop) }))
    }

    fn publish(&self, mut state: Value) {
        let version = self.version.fetch_add(1, Ordering::SeqCst) + 1;
        state["version"] = json!(version);
        state["namespaceDir"] = json!(self.namespace_dir());
        if self.connected() {
            self.outgoing.publish(state);
        }
        self.tell_squad(&WorkItemsEvent::Changed);
    }

    fn item_settled(&self, item: Value) {
        let mut settled = lock(&self.settled);
        settled.0 += 1;
        let seq = settled.0;
        if settled.1.len() >= SETTLED_KEPT {
            settled.1.pop_front();
        }
        settled.1.push_back((seq, item.clone()));
        // Queued under the lock that numbered it, so the queue holds the frames in seq order.
        let frame = json!({ "namespaceDir": self.namespace_dir(), "seq": seq, "item": item });
        let _ = self.settle_queue.send(frame);
        drop(settled);
        self.tell_squad(&WorkItemsEvent::Settled(item));
    }

    fn now(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn new_id(&self) -> String {
        random_uuid()
    }

    fn schedule(&self, ms: u64, run: Box<dyn FnOnce() + Send>) -> CancelTimer {
        let ports = self.self_arc();
        let task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if ports.disposed.load(Ordering::SeqCst) {
                return;
            }
            if ports.connected() {
                run();
            } else {
                // Fired while the pipe was down: it runs at the resync (timers restart, §12b.4.8).
                lock(&ports.parked).push(run);
            }
        });
        Box::new(move || task.abort())
    }

    fn catalog(&self) -> BoxFuture<Result<Catalog, PortError>> {
        let workspace = self.workspace.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let home = home_dir();
                let repos = list_folder_repos(&workspace, &FsRepoScanSource, None);
                let agents = load_agent_catalog(
                    &AgentCatalogOptions {
                        home_dir: home.to_string_lossy().into_owned(),
                        folder_root: workspace.clone(),
                        repos: repos.clone(),
                    },
                    &FsAgentFileSource,
                );
                let claude_agents = claude_agent_names(&home, Path::new(&workspace));
                Catalog {
                    repos,
                    agents,
                    claude_agents,
                }
            })
            .await
            .map_err(|error| PortError::new(error.to_string()))
        })
    }

    fn free_memory_bytes(&self) -> u64 {
        free_memory_bytes()
    }

    fn free_disk_bytes(&self, repo_path: &str) -> BoxFuture<Result<u64, PortError>> {
        let path = repo_path.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || free_disk_bytes(&path))
                .await
                .map_err(|error| PortError::new(error.to_string()))?
                .map_err(PortError::new)
        })
    }

    fn judge(&self, prompt: String, abort: Abort) -> BoxFuture<Result<String, PortError>> {
        let id = format!(
            "judge-{}",
            self.next_call.fetch_add(1, Ordering::SeqCst) + 1
        );
        // The id is the key: a turn sent again after a pipe drop joins the one Node runs.
        let call = self.call_node(
            "judge",
            json!({ "id": id, "prompt": prompt }),
            JUDGE_CALL,
            Reply::Plain,
        );
        let ports = self.self_arc();
        Box::pin(async move {
            tokio::select! {
                answer = call => Ok(answer?["result"].as_str().unwrap_or_default().to_owned()),
                () = abort.aborted() => {
                    // Node's AbortSignal; the cancel waits for the pipe as the turn would have.
                    let cancel = ports.call_node("judgeCancel", json!({ "id": id }), QUICK_CALL, Reply::Cancel);
                    tokio::spawn(async move {
                        let _ = cancel.await;
                    });
                    Err(PortError::new("Giám khảo đã bị dừng."))
                }
            }
        })
    }

    fn overlaps(&self) -> BoxFuture<Result<Vec<LedgerOverlapScan>, PortError>> {
        let inner = self
            .deps
            .ledger
            .as_ref()
            .map(|ledger| Arc::clone(ledger.inner()));
        Box::pin(async move {
            match inner {
                Some(inner) => Ok(inner.overlap_scans(true).await),
                None => Ok(Vec::new()),
            }
        })
    }

    fn board_watching(&self) -> bool {
        self.deps
            .ledger
            .as_ref()
            .is_some_and(|ledger| ledger.inner().watched())
    }

    fn run_start(&self, kind: RunKind, input: Value) -> String {
        let run_id = random_uuid();
        lock(&self.runs)
            .views
            .insert((kind, run_id.clone()), initial_view(kind, &run_id, &input));
        let sender = self.run_views.clone();
        let sink: ViewSink = Arc::new(move |view: &Value| {
            let _ = sender.send((kind, view.clone()));
        });
        let started = match self.deps.runners.as_ref() {
            Some(runners) => runners
                .start_internal(
                    self.generation,
                    runner_kind(kind),
                    run_params(kind, &run_id, &input),
                    sink,
                )
                .map_err(|error| error.to_string()),
            None => Err("runners is not served".to_owned()),
        };
        if let Err(error) = started {
            let detail = clip(&error, RUN_ERROR_DETAIL_MAX_CHARS);
            let message = match kind {
                RunKind::Claude => format!("Claude Code không chạy được: {detail}"),
                RunKind::Agy => detail,
            };
            let ports = self.self_arc();
            let id = run_id.clone();
            // As the stub's failed start: after the caller has the id.
            tokio::spawn(async move {
                ports.set_run(kind, &id, |view| {
                    view["state"] = json!("failed");
                    view["error"] = json!(message);
                });
            });
        }
        run_id
    }

    fn run_view(&self, kind: RunKind, run_id: &str) -> Option<Value> {
        lock(&self.runs)
            .views
            .get(&(kind, run_id.to_owned()))
            .cloned()
    }

    fn run_kill(&self, kind: RunKind, run_id: &str) {
        let running = lock(&self.runs)
            .views
            .get(&(kind, run_id.to_owned()))
            .is_some_and(|view| view["state"] == "running");
        if !running {
            return;
        }
        if let Some(runners) = self.deps.runners.as_ref() {
            runners.stop_internal(self.generation, runner_kind(kind), run_id, false);
        }
        self.set_run(kind, run_id, |view| {
            view["state"] = json!("killed");
            if let Some(object) = view.as_object_mut() {
                object.remove("result");
                object.remove("error");
            }
        });
    }

    fn run_forget(&self, kind: RunKind, run_id: &str) {
        if let Some(runners) = self.deps.runners.as_ref() {
            runners.stop_internal(self.generation, runner_kind(kind), run_id, true);
        }
        let listener = {
            let mut runs = lock(&self.runs);
            let removed = runs.views.remove(&(kind, run_id.to_owned()));
            // Claude's forget tells its listeners; agy's does not (as in Node).
            removed
                .and(runs.listener.clone())
                .filter(|_| kind == RunKind::Claude)
        };
        if let Some(listener) = listener {
            listener();
        }
    }

    fn on_run_change(&self, listener: Option<Box<dyn Fn() + Send + Sync>>) {
        lock(&self.runs).listener = listener.map(Arc::from);
    }

    fn claude_status(&self) -> Value {
        lock(&self.claude_status).clone()
    }

    fn claude_check(&self, force: bool) -> BoxFuture<Value> {
        let ports = self.self_arc();
        Box::pin(async move {
            let status = match ports.deps.runners.as_ref() {
                Some(runners) => runners.auth_check(ports.generation, force).await,
                None => json!({ "state": "unknown" }),
            };
            *lock(&ports.claude_status) = status.clone();
            status
        })
    }

    fn claude_mcp_names(&self, project_paths: &[String]) -> Vec<String> {
        mcp::server_names(&self.mcp_config(), project_paths)
    }

    fn claude_mcp_config(&self, project_path: &str, names: &[String]) -> String {
        mcp::config_json(&self.mcp_config(), project_path, names)
    }

    fn is_compact_squad_proposal(&self, proposal_id: &str) -> bool {
        // The squad in process reports its own proposals first: a batch it creates in process
        // carries no Node replica naming the batch's proposal.
        if lock(&self.squad).compact.contains(proposal_id) {
            return true;
        }
        self.replica
            .get()
            .is_some_and(|replica| replica.compact_proposals.iter().any(|id| id == proposal_id))
    }

    fn set_live_runner_limits(&self, live: u64, retained: u64) {
        let call = self.call_node(
            "setLiveRunnerLimits",
            json!({ "live": live, "retained": retained }),
            QUICK_CALL,
            Reply::Plain,
        );
        tokio::spawn(async move {
            // Void in Node too: a lost one is set again by the next pass.
            let _ = call.await;
        });
    }

    fn run_command(&self, plan: CommandPlan) -> BoxFuture<CommandResult> {
        Box::pin(run_command(plan))
    }

    fn fast_handoff_script(&self) -> String {
        home_dir()
            .join(".omp")
            .join("scripts")
            .join("fast-handoff.ps1")
            .to_string_lossy()
            .into_owned()
    }

    fn read_handoff(&self, worktree_path: &str) -> BoxFuture<Result<Option<String>, PortError>> {
        let path = Path::new(worktree_path).join("HANDOFF.md");
        Box::pin(async move {
            match tokio::fs::read_to_string(&path).await {
                Ok(text) => Ok(Some(text)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(PortError::new(error.to_string())),
            }
        })
    }

    fn write_handoff(
        &self,
        worktree_path: &str,
        content: &str,
    ) -> BoxFuture<Result<(), PortError>> {
        let (path, content) = (
            Path::new(worktree_path).join("HANDOFF.md"),
            content.to_owned(),
        );
        Box::pin(async move {
            tokio::fs::write(&path, content)
                .await
                .map_err(|error| PortError::new(error.to_string()))
        })
    }
}

#[cfg(test)]
mod tests;

impl RealPorts {
    /// `Ports` methods take `&self`; the futures they return own a strong handle instead.
    fn self_arc(&self) -> Arc<Self> {
        // Every RealPorts lives in the Arc `new` built, and `&self` keeps that Arc alive.
        self.this
            .upgrade()
            .unwrap_or_else(|| unreachable!("RealPorts outlived its Arc"))
    }
}

/// A random UUID (version 4), as Node's `randomUUID()`.
pub(crate) fn random_uuid() -> String {
    let hex = pa_rpc::Secret::generate().map_or_else(
        |_| format!("{:032x}", std::process::id()),
        |secret| secret.expose().chars().take(32).collect(),
    );
    let mut digits: Vec<char> = format!("{hex:0>32}").chars().take(32).collect();
    digits[12] = '4';
    digits[16] = ['8', '9', 'a', 'b'][digits[16].to_digit(16).unwrap_or(0) as usize % 4];
    let text: String = digits.into_iter().collect();
    format!(
        "{}-{}-{}-{}-{}",
        &text[..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..]
    )
}

/// What the folder's squad hears of its work items, in process (task 3.8): Node's `onChange`
/// and `onItemSettled` listeners, in the order the service told them.
#[derive(Debug, Clone)]
pub(crate) enum WorkItemsEvent {
    /// A commit published the state.
    Changed,
    /// An item settled: the item as the board sees it.
    Settled(Value),
}

impl RealPorts {
    /// Every later event goes to the returned receiver (a closed one is dropped at the next send).
    pub(super) fn squad_subscribe(&self) -> mpsc::UnboundedReceiver<WorkItemsEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        lock(&self.squad).listeners.push(sender);
        receiver
    }

    /// The compact proposals the squad holds now.
    pub(super) fn set_squad_compact(&self, ids: std::collections::HashSet<String>) {
        lock(&self.squad).compact = ids;
    }

    /// The coordinator's sessions as the squad's team reads them: `(id, code, name, status)`.
    pub(super) fn squad_sessions(&self) -> Vec<(String, String, String, String)> {
        self.replica.get().map_or_default(|replica| {
            replica
                .sessions
                .iter()
                .map(|s| {
                    (
                        s.id.clone(),
                        s.code.clone(),
                        s.name.clone(),
                        s.status.clone(),
                    )
                })
                .collect()
        })
    }

    fn tell_squad(&self, event: &WorkItemsEvent) {
        lock(&self.squad)
            .listeners
            .retain(|listener| listener.send(event.clone()).is_ok());
    }
}
