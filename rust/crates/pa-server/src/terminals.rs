//! The board's terminals under `--engine rust` (task 3.10 c): the client side of the
//! `terminal` slice that Node's stub `server/src/rust/terminal.ts` is under `--engine node`.
//! A terminal is a handle `(id, serial)`: `terminal.create` spawns it in the slice, which
//! streams `terminal.data {id, serial, data, offset}` and one `terminal.exit`; a cloud
//! terminal the fleet slice opens arrives as `terminal.opened`.
//!
//! An attach is snapshot-then-live (`terminalRoutes.ts:95-125`): the viewer holds the chunks
//! that arrive until the snapshot it asked for comes back, gets the screen as its first frame,
//! then only the chunks past the snapshot's offset. The services pipe is in process and never
//! drops, so the stub's resync, blink buffer and re-fetch have nothing to recover here.
//!
//! Scope: one [`Terminals`] per board process; a [`Session`] per terminal handle; one
//! viewer queue per attached socket (`/terminal` or `/share-ws`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::company::services::Services;

/// `TERMINAL_DEFAULT_COLS` / `TERMINAL_DEFAULT_ROWS` (`constants.ts:157-158`).
pub const DEFAULT_COLS: u16 = 80;
/// See [`DEFAULT_COLS`].
pub const DEFAULT_ROWS: u16 = 24;
/// `TERMINAL_TERM_NAME`.
pub const TERM_NAME: &str = "xterm-256color";
/// Frames queued for one viewer before it counts as a stalled reader and is cut off.
pub const VIEWER_QUEUE: usize = 4_096;
/// `CREATE_DEADLINE_MS` of the stub.
const CREATE_DEADLINE: Duration = Duration::from_secs(30);
/// Bound on the stop's `terminal.disposeAll`.
const DISPOSE_ALL_DEADLINE: Duration = Duration::from_secs(5);
/// Bound on the light calls (write, resize, snapshot, dispose).
const CALL_DEADLINE: Duration = Duration::from_secs(30);
/// A spawn that never answered, or failed: the process never ran (`SPAWN_FAILED_EXIT`).
const SPAWN_FAILED_EXIT: i64 = 1;
/// `isValidDimension`: 1..=1000.
const MAX_DIMENSION: u64 = 1_000;

/// One frame of the terminal data plane (`core/src/terminalFrames.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// The whole screen, first on every attach.
    Replay {
        /// The serialized screen.
        data: String,
        /// Its geometry.
        cols: u16,
        /// Its geometry.
        rows: u16,
    },
    /// Live output.
    Output(String),
    /// The process ended.
    Exit(i64),
}

impl Frame {
    /// `encodeTerminalFrame`.
    #[must_use]
    pub fn encode(&self) -> String {
        match self {
            Self::Replay { data, cols, rows } => {
                json!({ "type": "replay", "data": data, "cols": cols, "rows": rows }).to_string()
            }
            Self::Output(data) => json!({ "type": "output", "data": data }).to_string(),
            Self::Exit(code) => json!({ "type": "exit", "exitCode": code }).to_string(),
        }
    }
}

/// One attached viewer: holding until its snapshot is answered, then live.
struct Viewer {
    id: u64,
    tx: mpsc::Sender<Frame>,
    holding: bool,
    watermark: u64,
    held: Vec<(String, u64)>,
}

impl Viewer {
    /// Queues a frame; false when the viewer is gone or stalled (it is then dropped).
    fn send(&self, frame: Frame) -> bool {
        self.tx.try_send(frame).is_ok()
    }
}

#[derive(Default)]
struct State {
    /// Offset of the last chunk received.
    stream: u64,
    exit: Option<i64>,
    viewers: Vec<Viewer>,
    exit_listeners: Vec<Box<dyn FnOnce(i64) + Send>>,
}

/// A live (or just-exited) terminal handle.
pub struct Session {
    /// The agent id (or cloud terminal id) it serves.
    pub id: i64,
    serial: String,
    size: Mutex<(u16, u16)>,
    pid: AtomicU32,
    state: Mutex<State>,
    owner: Weak<Terminals>,
    /// This terminal's calls to the slice, run one at a time in the order they were made
    /// (Node sends them synchronously; a task per call could reorder keystrokes).
    jobs: OnceLock<mpsc::UnboundedSender<Job>>,
    error: OnceLock<String>,
}

/// One call to the slice, not started until its turn.
type Job = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// A queue whose jobs run one after another, each to its end, in send order.
fn ordered() -> mpsc::UnboundedSender<Job> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Job>();
    tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            job.await;
        }
    });
    tx
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .field("serial", &self.serial)
            .finish_non_exhaustive()
    }
}

impl Session {
    fn new(id: i64, serial: String, cols: u16, rows: u16, owner: Weak<Terminals>) -> Self {
        Self {
            id,
            serial,
            size: Mutex::new((cols, rows)),
            pid: AtomicU32::new(0),
            state: Mutex::default(),
            owner,
            jobs: OnceLock::new(),
            error: OnceLock::new(),
        }
    }

    /// Runs `job` after every call this terminal made before it.
    fn enqueue(&self, job: Job) {
        let _ = self.jobs.get_or_init(ordered).send(job);
    }

    /// The process id, 0 until the slice reported it.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid.load(Ordering::Relaxed)
    }

    /// Why the terminal failed; set before its exit is told, `None` when nothing failed.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.get().map(String::as_str)
    }

    /// Ends the handle with what failed it.
    fn failed(&self, error: &str, code: i64) {
        let _ = self.error.set(error.to_owned());
        self.exited(code);
    }

    /// The current geometry.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        *lock(&self.size)
    }

    /// Whether the process ended.
    #[must_use]
    pub fn has_exited(&self) -> bool {
        lock(&self.state).exit.is_some()
    }

    fn handle(&self) -> Value {
        json!({ "id": self.id, "serial": self.serial })
    }

    fn services(&self) -> Option<Arc<Services>> {
        self.owner.upgrade().map(|t| Arc::clone(&t.services))
    }

    /// Runs `listener` once when the process ends (at once when it already did).
    pub fn on_exit(&self, listener: impl FnOnce(i64) + Send + 'static) {
        let mut state = lock(&self.state);
        match state.exit {
            Some(code) => {
                drop(state);
                listener(code);
            }
            None => state.exit_listeners.push(Box::new(listener)),
        }
    }

    /// Attaches a viewer: its first frame is the screen, then the output past it, then the
    /// exit. The queue ends (its sender drops) after the exit or when the viewer stalls.
    pub async fn attach(self: &Arc<Self>) -> mpsc::Receiver<Frame> {
        let (tx, rx) = mpsc::channel(VIEWER_QUEUE);
        let viewer_id = {
            let mut state = lock(&self.state);
            if let Some(code) = state.exit {
                let (cols, rows) = self.size();
                let _ = tx.try_send(Frame::Replay {
                    data: String::new(),
                    cols,
                    rows,
                });
                let _ = tx.try_send(Frame::Exit(code));
                return rx;
            }
            // Sockets that closed since the last output leave their viewer behind; drop them here
            // so a quiet terminal reloaded many times does not keep them all.
            state.viewers.retain(|viewer| !viewer.tx.is_closed());
            let id = NEXT_VIEWER.fetch_add(1, Ordering::Relaxed);
            state.viewers.push(Viewer {
                id,
                tx,
                holding: true,
                watermark: 0,
                held: Vec::new(),
            });
            id
        };
        let snapshot = self.fetch_snapshot().await;
        self.release(viewer_id, snapshot);
        rx
    }

    /// `terminal.snapshot`: `(screen, offset)`; an ended terminal answers its tail and
    /// ends the handle. `None` when the call failed.
    async fn fetch_snapshot(&self) -> Option<(String, u64)> {
        let services = self.services()?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let params = self.handle();
        // In the queue: the screen comes after the keystrokes typed before the attach.
        self.enqueue(Box::pin(async move {
            let _ = tx.send(
                services
                    .call("terminal.snapshot", params, CALL_DEADLINE)
                    .await,
            );
        }));
        let answer = rx.await.ok()?.ok()?;
        let offset = answer["offset"].as_u64()?;
        if answer.get("exited").is_some() {
            // The `terminal.exit` notification ends the handle, after the data queued before it:
            // ending here would drop those last chunks for the viewers already watching.
            let tail = answer["tail"].as_str().unwrap_or_default().to_owned();
            return Some((tail, offset));
        }
        Some((answer["data"].as_str()?.to_owned(), offset))
    }

    /// Sends the viewer its screen, then what it held past the snapshot; it goes live.
    fn release(&self, viewer_id: u64, snapshot: Option<(String, u64)>) {
        let (cols, rows) = self.size();
        let mut state = lock(&self.state);
        let ended = state.exit;
        let Some(index) = state.viewers.iter().position(|v| v.id == viewer_id) else {
            return;
        };
        // No screen: an empty one, and the held chunks are all the viewer gets.
        let (data, offset) = snapshot.unwrap_or_default();
        let viewer = &mut state.viewers[index];
        let mut alive = viewer.send(Frame::Replay { data, cols, rows });
        viewer.holding = false;
        viewer.watermark = offset;
        for (chunk, at) in std::mem::take(&mut viewer.held) {
            if alive && at > offset {
                alive = viewer.send(Frame::Output(chunk));
            }
        }
        if let Some(code) = ended {
            let _ = viewer.send(Frame::Exit(code));
            state.viewers.remove(index);
        } else if !alive {
            state.viewers.remove(index);
        }
    }

    /// A chunk of output (in offset order; a repeat is ignored).
    fn data(&self, data: &str, offset: u64) {
        let mut state = lock(&self.state);
        if state.exit.is_some() || offset <= state.stream {
            return;
        }
        state.stream = offset;
        state.viewers.retain_mut(|viewer| {
            if viewer.holding {
                viewer.held.push((data.to_owned(), offset));
                true
            } else {
                offset <= viewer.watermark || viewer.send(Frame::Output(data.to_owned()))
            }
        });
    }

    /// Ends the handle once: live viewers get the exit, holding ones get it after their screen.
    fn exited(&self, code: i64) {
        let listeners = {
            let mut state = lock(&self.state);
            if state.exit.is_some() {
                return;
            }
            state.exit = Some(code);
            state.viewers.retain(|viewer| {
                if viewer.holding {
                    return true;
                }
                let _ = viewer.send(Frame::Exit(code));
                false
            });
            std::mem::take(&mut state.exit_listeners)
        };
        if let Some(owner) = self.owner.upgrade() {
            owner.forget(self);
        }
        for listener in listeners {
            listener(code);
        }
    }

    /// Types into the terminal (void: a failure never reaches the caller).
    pub fn write(&self, data: &str) {
        if self.has_exited() {
            return;
        }
        let mut params = self.handle();
        params["data"] = json!(data);
        self.fire("terminal.write", params);
    }

    /// Resizes the terminal; a size outside 1..=1000 is ignored (`isValidDimension`).
    pub fn resize(&self, cols: u64, rows: u64) {
        let valid = |n: u64| (1..=MAX_DIMENSION).contains(&n);
        if self.has_exited() || !valid(cols) || !valid(rows) {
            return;
        }
        let (Ok(c), Ok(r)) = (u16::try_from(cols), u16::try_from(rows)) else {
            return;
        };
        *lock(&self.size) = (c, r);
        let mut params = self.handle();
        params["cols"] = json!(c);
        params["rows"] = json!(r);
        self.fire("terminal.resize", params);
    }

    /// Kills the process (void); its exit still arrives as `terminal.exit`.
    pub fn dispose(&self) {
        if !self.has_exited() {
            self.fire("terminal.dispose", self.handle());
        }
    }

    fn fire(&self, method: &'static str, params: Value) {
        let Some(services) = self.services() else {
            return;
        };
        self.enqueue(Box::pin(async move {
            let _ = services.call(method, params, CALL_DEADLINE).await;
        }));
    }
}

static NEXT_VIEWER: AtomicU64 = AtomicU64::new(1);

fn exit_code(frame: &Value) -> i64 {
    frame["exitCode"].as_i64().unwrap_or(SPAWN_FAILED_EXIT)
}

/// What to spawn (`CreatePtySessionOptions`).
#[derive(Debug, Clone)]
pub struct Spawn {
    /// The agent id the terminal serves.
    pub id: i64,
    /// The program, looked up on PATH by the slice (never a shell line).
    pub file: String,
    /// Its arguments, one per argv entry.
    pub args: Vec<String>,
    /// Its working directory.
    pub cwd: String,
    /// Variables on top of the board's own environment.
    pub env: Vec<(String, String)>,
}

/// The terminals of this board (`PtySessionManager`'s surface).
pub struct Terminals {
    services: Arc<Services>,
    enabled: bool,
    /// The terminal each id names now.
    sessions: Mutex<HashMap<i64, Arc<Session>>>,
    /// Every handle not exited yet, by serial.
    handles: Mutex<HashMap<String, Arc<Session>>>,
    serials: AtomicU64,
}

impl std::fmt::Debug for Terminals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminals")
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

impl Terminals {
    /// The terminals over the in-process slice; `enabled` is false under `--no-terminal`.
    #[must_use]
    pub fn new(services: Arc<Services>, enabled: bool) -> Arc<Self> {
        let terminals = Arc::new(Self {
            services,
            enabled,
            sessions: Mutex::default(),
            handles: Mutex::default(),
            serials: AtomicU64::new(0),
        });
        terminals.wire();
        terminals
    }

    fn wire(self: &Arc<Self>) {
        let data = Arc::downgrade(self);
        self.services.on(
            "terminal.data",
            Arc::new(move |params: &Value| {
                let (Some(t), Some(text), Some(offset)) = (
                    data.upgrade(),
                    params["data"].as_str(),
                    params["offset"].as_u64(),
                ) else {
                    return;
                };
                if let Some(session) = t.by_serial(params) {
                    session.data(text, offset);
                }
            }),
        );
        let exit = Arc::downgrade(self);
        self.services.on(
            "terminal.exit",
            Arc::new(move |params: &Value| {
                if let Some(session) = exit.upgrade().and_then(|t| t.by_serial(params)) {
                    if let Some(error) = params["error"].as_str() {
                        eprintln!(
                            "[Pixel Agents] Terminal: agent {} ended: {error}",
                            session.id
                        );
                        session.failed(error, exit_code(params));
                    } else {
                        session.exited(exit_code(params));
                    }
                }
            }),
        );
        let opened = Arc::downgrade(self);
        self.services.on(
            "terminal.opened",
            Arc::new(move |params: &Value| {
                if let Some(t) = opened.upgrade() {
                    t.adopt(params);
                }
            }),
        );
        self.services.on(
            "terminal.log",
            Arc::new(|params: &Value| {
                if let Some(message) = params["message"].as_str() {
                    eprintln!("{message}");
                }
            }),
        );
    }

    fn by_serial(&self, params: &Value) -> Option<Arc<Session>> {
        let serial = params["serial"].as_str()?;
        lock(&self.handles).get(serial).cloned()
    }

    /// A terminal the fleet slice opened (`terminal.opened`), announced before the reply naming it.
    fn adopt(self: &Arc<Self>, params: &Value) {
        let (Some(id), Some(serial)) = (params["id"].as_i64(), params["serial"].as_str()) else {
            return;
        };
        if lock(&self.handles).contains_key(serial) {
            return;
        }
        let dim = |key: &str, default: u16| {
            params[key]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(default)
        };
        let session = Arc::new(Session::new(
            id,
            serial.to_owned(),
            dim("cols", DEFAULT_COLS),
            dim("rows", DEFAULT_ROWS),
            Arc::downgrade(self),
        ));
        if let Some(pid) = params["pid"].as_u64().and_then(|p| u32::try_from(p).ok()) {
            session.pid.store(pid, Ordering::Relaxed);
        }
        self.install(session);
    }

    /// Makes `session` the terminal of its id; a previous one is disposed.
    fn install(&self, session: Arc<Session>) {
        lock(&self.handles).insert(session.serial.clone(), Arc::clone(&session));
        if let Some(old) = lock(&self.sessions).insert(session.id, session) {
            old.dispose();
        }
    }

    /// Drops an ended handle from both maps (its id keeps a newer terminal).
    fn forget(&self, session: &Session) {
        lock(&self.handles).remove(&session.serial);
        let mut sessions = lock(&self.sessions);
        if sessions
            .get(&session.id)
            .is_some_and(|s| s.serial == session.serial)
        {
            sessions.remove(&session.id);
        }
    }

    /// Whether the board may open terminals (false under `--no-terminal`).
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.enabled
    }

    /// The terminal of `id`, if one runs.
    #[must_use]
    pub fn get(&self, id: i64) -> Option<Arc<Session>> {
        lock(&self.sessions).get(&id).cloned()
    }

    /// Whether `id` has a running terminal.
    #[must_use]
    pub fn has(&self, id: i64) -> bool {
        lock(&self.sessions).contains_key(&id)
    }

    /// Kills the terminal of `id`, if any.
    pub fn dispose(&self, id: i64) {
        let session = lock(&self.sessions).remove(&id);
        if let Some(session) = session {
            session.dispose();
        }
    }

    /// Kills every terminal (the board stops); bounded, never fails.
    pub async fn dispose_all(&self) {
        lock(&self.sessions).clear();
        if lock(&self.handles).is_empty() {
            return;
        }
        let _ = self
            .services
            .call("terminal.disposeAll", json!({}), DISPOSE_ALL_DEADLINE)
            .await;
    }

    /// Spawns a terminal (argv only) and returns its handle at once; a failed spawn ends it
    /// with exit code 1. `None` when terminals are off.
    pub fn create(self: &Arc<Self>, spawn: &Spawn) -> Option<Arc<Session>> {
        if !self.enabled {
            return None;
        }
        let serial = format!("r{}", self.serials.fetch_add(1, Ordering::Relaxed) + 1);
        let session = Arc::new(Session::new(
            spawn.id,
            serial.clone(),
            DEFAULT_COLS,
            DEFAULT_ROWS,
            Arc::downgrade(self),
        ));
        self.install(Arc::clone(&session));
        let params = create_params(spawn, &serial);
        let services = Arc::clone(&self.services);
        let created = Arc::clone(&session);
        // First in the terminal's queue: nothing reaches the slice before the spawn.
        session.enqueue(Box::pin(async move {
            match services
                .call("terminal.create", params, CREATE_DEADLINE)
                .await
            {
                Ok(answer) => match answer["pid"].as_u64().and_then(|p| u32::try_from(p).ok()) {
                    Some(pid) => created.pid.store(pid, Ordering::Relaxed),
                    // No pid: a dispose that came first dropped the create; nothing runs.
                    None => created.exited(SPAWN_FAILED_EXIT),
                },
                Err(error) => {
                    eprintln!(
                        "[Pixel Agents] Terminal: agent {} spawn failed: {error}",
                        created.id
                    );
                    created.failed(&error.to_string(), SPAWN_FAILED_EXIT);
                }
            }
        }));
        Some(session)
    }
}

/// The board's environment, then the spawn's, then `TERM` (`spawnEnv` of the stub).
fn create_params(spawn: &Spawn, serial: &str) -> Value {
    let mut env: serde_json::Map<String, Value> = std::env::vars()
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    for (key, value) in &spawn.env {
        env.insert(key.clone(), json!(value));
    }
    env.insert("TERM".to_owned(), json!(TERM_NAME));
    json!({
        "id": spawn.id, "serial": serial, "file": spawn.file, "args": spawn.args,
        "cwd": spawn.cwd, "env": env, "cols": DEFAULT_COLS, "rows": DEFAULT_ROWS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Arc<Session> {
        Arc::new(Session::new(7, "r1".to_owned(), 80, 24, Weak::new()))
    }

    fn drain(rx: &mut mpsc::Receiver<Frame>) -> Vec<Frame> {
        let mut frames = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            frames.push(frame);
        }
        frames
    }

    fn holding_viewer(session: &Session) -> (u64, mpsc::Receiver<Frame>) {
        let (tx, rx) = mpsc::channel(VIEWER_QUEUE);
        lock(&session.state).viewers.push(Viewer {
            id: 1,
            tx,
            holding: true,
            watermark: 0,
            held: Vec::new(),
        });
        (1, rx)
    }

    /// TC-TERM-ATTACH-01: the screen first, then only the chunks past the snapshot, each once.
    #[test]
    fn a_viewer_gets_the_screen_then_only_the_output_past_it() {
        let session = session();
        let (viewer, mut rx) = holding_viewer(&session);
        session.data("a", 1);
        session.data("bc", 3);
        session.data("bc", 3);
        session.release(viewer, Some(("SCREEN".to_owned(), 1)));
        session.data("d", 4);
        session.data("d", 4);
        assert_eq!(
            drain(&mut rx),
            [
                Frame::Replay {
                    data: "SCREEN".to_owned(),
                    cols: 80,
                    rows: 24
                },
                Frame::Output("bc".to_owned()),
                Frame::Output("d".to_owned()),
            ]
        );
    }

    /// TC-TERM-ATTACH-02: an exit while the viewer waits for its screen comes after the screen.
    #[test]
    fn an_exit_while_holding_follows_the_screen() {
        let session = session();
        let (viewer, mut rx) = holding_viewer(&session);
        session.data("bye", 3);
        session.exited(0);
        session.release(viewer, None);
        assert_eq!(
            drain(&mut rx),
            [
                Frame::Replay {
                    data: String::new(),
                    cols: 80,
                    rows: 24
                },
                Frame::Output("bye".to_owned()),
                Frame::Exit(0),
            ]
        );
        assert!(
            lock(&session.state).viewers.is_empty(),
            "the ended viewer is dropped"
        );
    }

    #[test]
    fn a_live_viewer_gets_the_exit_once_and_exit_listeners_run_once() {
        let session = session();
        let (viewer, mut rx) = holding_viewer(&session);
        session.release(viewer, Some((String::new(), 0)));
        let (tx, mut heard) = mpsc::unbounded_channel();
        session.on_exit(move |code| {
            let _ = tx.send(code);
        });
        session.exited(3);
        session.exited(4);
        assert_eq!(drain(&mut rx)[1..], [Frame::Exit(3)]);
        assert_eq!(heard.try_recv().ok(), Some(3));
        assert!(heard.try_recv().is_err());
    }

    #[test]
    fn a_stalled_viewer_is_dropped_not_waited_for() {
        let session = session();
        let (tx, _rx) = mpsc::channel(1);
        lock(&session.state).viewers.push(Viewer {
            id: 9,
            tx,
            holding: false,
            watermark: 0,
            held: Vec::new(),
        });
        session.data("1", 1);
        session.data("2", 2);
        assert!(lock(&session.state).viewers.is_empty());
    }

    /// TC-TERM-ORDER-01: calls reach the slice in the order they were made, even when an
    /// earlier one is slower than a later one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn queued_calls_run_one_at_a_time_in_order() {
        let session = session();
        let seen = Arc::new(Mutex::new(Vec::new()));
        for n in 0..20_u64 {
            let seen = Arc::clone(&seen);
            session.enqueue(Box::pin(async move {
                tokio::time::sleep(Duration::from_millis((20 - n) % 7)).await;
                lock(&seen).push(n);
            }));
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        session.enqueue(Box::pin(async move {
            let _ = tx.send(());
        }));
        rx.await.expect("the queue runs");
        assert_eq!(*lock(&seen), (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn frames_encode_as_node_does() {
        assert_eq!(
            Frame::Replay {
                data: "x".to_owned(),
                cols: 80,
                rows: 24
            }
            .encode(),
            r#"{"cols":80,"data":"x","rows":24,"type":"replay"}"#
        );
        assert_eq!(Frame::Exit(0).encode(), r#"{"exitCode":0,"type":"exit"}"#);
    }

    #[test]
    fn create_params_put_term_last_and_keep_argv_whole() {
        let spawn = Spawn {
            id: 3,
            file: "claude".to_owned(),
            args: vec!["--session-id".to_owned(), "a b".to_owned()],
            cwd: "C:/w".to_owned(),
            env: vec![
                ("PWD".to_owned(), "C:/w".to_owned()),
                ("TERM".to_owned(), "dumb".to_owned()),
            ],
        };
        let params = create_params(&spawn, "r1");
        assert_eq!(params["args"], json!(["--session-id", "a b"]));
        assert_eq!(params["env"]["TERM"], TERM_NAME);
        assert_eq!(params["env"]["PWD"], "C:/w");
        assert_eq!(
            (params["cols"].as_u64(), params["rows"].as_u64()),
            (Some(80), Some(24))
        );
    }
}
