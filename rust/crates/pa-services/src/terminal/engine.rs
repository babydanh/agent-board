//! The terminals of the `terminal` slice: `pa_os::pty::PtyHost` driven in-process.
//!
//! `PtyHost` speaks the NDJSON protocol of `company-pty-host`; here its frames go to an in-process
//! sink instead of stdout. The host writes a data frame under the terminal's mirror lock after the
//! bytes were parsed, and answers a snapshot under the same lock, so the byte offset the sink keeps
//! per terminal is exactly what a snapshot covers (design §12b.4.5, snapshot-then-live).
//!
//! Every terminal belongs to the Node generation that created it and is keyed by
//! `<generation>:<serial>` (the serial is minted by the stub per `create`, so a re-created agent id
//! never receives the frames of the terminal it replaced). A generation that closed is remembered:
//! a late `create` from it is refused and spawns nothing.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pa_os::pty::{Control, PtyHost};
use serde_json::{Value, json};

/// `TERM` of the spawned terminals (`TERMINAL_TERM_NAME` in `server/src/constants.ts`).
const TERM_NAME: &str = "xterm-256color";
/// Ended terminals whose exit is kept for the stub's reconciliation after a pipe blink.
const EXITED_KEPT: usize = 256;
/// The `error` of a terminal ended because its input queue overflowed.
pub(crate) const INPUT_OVERFLOW: &str = "terminal_input_overflow";

/// Where the engine sends a terminal's output and its exit.
pub(crate) trait Outlet: Send + Sync + 'static {
    /// One output chunk `{id, serial, data, offset}`; may block (backpressure).
    fn data(&self, generation: u64, frame: &Value);
    /// The one frame that ends a terminal `{id, serial, exitCode, error?}`.
    fn exit(&self, generation: u64, frame: &Value);
}

/// What `terminal.create` asks for.
#[derive(Debug, Clone)]
pub(crate) struct CreateSpec {
    pub id: i64,
    pub serial: String,
    pub file: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub cols: u16,
    pub rows: u16,
}

/// A reserved terminal, spawned by [`Engine::spawn`].
#[derive(Debug)]
pub(crate) struct Ticket {
    key: String,
    replaces: Option<String>,
}

/// Remembers that `key` was disposed before it was booked; the oldest go past [`EXITED_KEPT`].
fn cancel(state: &mut State, key: String) {
    if state.cancelled.insert(key.clone()) {
        state.cancelled_order.push_back(key);
    }
    while state.cancelled_order.len() > EXITED_KEPT {
        if let Some(old) = state.cancelled_order.pop_front() {
            state.cancelled.remove(&old);
        }
    }
}

/// What [`Engine::dispose_mark`] found.
#[derive(Debug)]
pub(crate) struct DisposeMark {
    pub kill: Option<String>,
    pub was_current: bool,
}

/// One terminal, from its reservation until its exit.
struct Term {
    generation: u64,
    id: i64,
    serial: String,
    pid: Option<u32>,
    /// UTF-8 bytes of output sent so far.
    offset: u64,
    /// A dispose or a generation close came before the spawn finished.
    kill_requested: bool,
    error: Option<&'static str>,
    /// Kills the whole process tree when dropped (Windows; on Unix the PTY's session leader
    /// takes its process group down with SIGHUP when the PTY closes).
    #[cfg(windows)]
    job: Option<pa_os::job::KillOnCloseJob>,
}

/// How a terminal ended.
struct Exited {
    generation: u64,
    id: i64,
    serial: String,
    exit_code: u64,
    error: Option<&'static str>,
}

/// `reserve` of a terminal whose `dispose` came first (its create was still queued).
pub(crate) const DISPOSED: &str = "terminal_disposed";

#[derive(Default)]
struct State {
    terms: HashMap<String, Term>,
    /// The terminal each `(generation, id)` names now (`has`/`get` in Node).
    current: HashMap<(u64, i64), String>,
    closed: HashSet<u64>,
    exited: HashMap<String, Exited>,
    exited_order: VecDeque<String>,
    /// Terminals disposed before their (still queued) create booked them, oldest first.
    cancelled: HashSet<String>,
    cancelled_order: VecDeque<String>,
}

/// What the sink shares with the engine.
struct Shared {
    state: Mutex<State>,
    outlet: Box<dyn Outlet>,
    /// Replies of the requests in flight, by request id; the snapshot ones name their terminal.
    replies: Mutex<HashMap<String, Pending>>,
}

#[derive(Default)]
struct Pending {
    key: Option<String>,
    reply: Option<Value>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn term_key(generation: u64, serial: &str) -> String {
    format!("{generation}:{serial}")
}

/// The terminals of one host process.
pub(crate) struct Engine {
    host: PtyHost,
    shared: Arc<Shared>,
    next_request: AtomicU64,
}

impl Engine {
    pub(crate) fn new(outlet: Box<dyn Outlet>) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            outlet,
            replies: Mutex::default(),
        });
        let sink = Sink {
            shared: Arc::clone(&shared),
            line: Vec::new(),
        };
        Self {
            host: PtyHost::new(Box::new(sink)),
            shared,
            next_request: AtomicU64::new(0),
        }
    }

    /// Books `spec` for `generation` (memory only, so it runs in `Service::call`): from now on a
    /// dispose of the id or a close of the generation also ends the terminal about to be spawned.
    pub(crate) fn reserve(&self, generation: u64, spec: &CreateSpec) -> Result<Ticket, String> {
        let mut state = lock(&self.shared.state);
        if state.closed.contains(&generation) {
            return Err("terminal_generation_closed".to_owned());
        }
        let key = term_key(generation, &spec.serial);
        if state.cancelled.remove(&key) {
            return Err(DISPOSED.to_owned());
        }
        if state.terms.contains_key(&key) || state.exited.contains_key(&key) {
            return Err("terminal_serial_used".to_owned());
        }
        let replaces = state.current.insert((generation, spec.id), key.clone());
        state.terms.insert(
            key.clone(),
            Term {
                generation,
                id: spec.id,
                serial: spec.serial.clone(),
                pid: None,
                offset: 0,
                kill_requested: false,
                error: None,
                #[cfg(windows)]
                job: None,
            },
        );
        Ok(Ticket { key, replaces })
    }

    /// Spawns a reserved terminal (blocking: run it off the RPC read loop). The terminal the id
    /// named before is killed first, as `PtySessionManager.create` disposes it.
    pub(crate) fn spawn(&self, ticket: &Ticket, spec: &CreateSpec) -> Result<u32, String> {
        if let Some(old) = &ticket.replaces {
            self.kill(old);
        }
        let reply = self.request(
            &json!({
                "op": "spawn",
                "sessionId": ticket.key,
                "spec": {
                    "file": spec.file,
                    "args": spec.args,
                    "cwd": spec.cwd,
                    "env": spec.env,
                    "cols": spec.cols,
                    "rows": spec.rows,
                    "term": TERM_NAME,
                },
            }),
            None,
        );
        let Some(pid) = reply["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
        else {
            self.forget(&ticket.key, spec.id);
            let message = reply["message"].as_str().unwrap_or("spawn failed");
            return Err(message.to_owned());
        };
        #[cfg(windows)]
        let job = pa_os::job::KillOnCloseJob::new()
            .and_then(|job| job.assign_pid(pid).map(|()| job))
            .ok();
        let kill = {
            let mut state = lock(&self.shared.state);
            let closed = state.closed.contains(&ticket_generation(&ticket.key));
            match state.terms.get_mut(&ticket.key) {
                Some(term) => {
                    term.pid = Some(pid);
                    #[cfg(windows)]
                    {
                        term.job = job;
                    }
                    term.kill_requested || closed
                }
                // Exited already: nothing left to kill.
                None => false,
            }
        };
        if kill {
            self.kill(&ticket.key);
        }
        Ok(pid)
    }

    /// Drops a reservation whose spawn failed.
    fn forget(&self, key: &str, id: i64) {
        let mut state = lock(&self.shared.state);
        if let Some(term) = state.terms.remove(key)
            && state
                .current
                .get(&(term.generation, id))
                .is_some_and(|k| k == key)
        {
            state.current.remove(&(term.generation, id));
        }
    }

    /// Types `data` into a terminal; an unknown or ended one ignores it (blocking).
    pub(crate) fn write(&self, generation: u64, serial: &str, data: &str) {
        let key = term_key(generation, serial);
        if !lock(&self.shared.state).terms.contains_key(&key) {
            return;
        }
        self.request(
            &json!({"op": "write", "sessionId": key, "data": data}),
            None,
        );
    }

    /// Resizes a terminal and its mirror; a size the host refuses is ignored (blocking).
    pub(crate) fn resize(&self, generation: u64, serial: &str, cols: u16, rows: u16) {
        let key = term_key(generation, serial);
        if !lock(&self.shared.state).terms.contains_key(&key) {
            return;
        }
        self.request(
            &json!({"op": "resize", "sessionId": key, "cols": cols, "rows": rows}),
            None,
        );
    }

    /// `{data, offset}` of a live terminal, `{exited: {exitCode, error}}` of an ended one, or
    /// `{unknown: true}` (blocking).
    pub(crate) fn snapshot(&self, generation: u64, serial: &str) -> Value {
        let key = term_key(generation, serial);
        if let Some(exited) = lock(&self.shared.state).exited.get(&key) {
            return json!({"exited": exit_status(exited)});
        }
        let reply = self.request(
            &json!({"op": "snapshot", "sessionId": key}),
            Some(key.clone()),
        );
        let decoded = reply["snapshot"]
            .as_str()
            .and_then(|text| STANDARD.decode(text).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        match decoded {
            Some(data) => json!({"data": data, "offset": reply["offset"]}),
            // Ended between the two looks: its exit has been recorded by now.
            None => lock(&self.shared.state).exited.get(&key).map_or_else(
                || json!({"unknown": true}),
                |e| json!({"exited": exit_status(e)}),
            ),
        }
    }

    /// Takes the terminal `serial` off the live list (memory only). `kill` names it when it runs;
    /// `None` when it is gone or its spawn is still running (it is then killed as soon as it
    /// starts). `was_current` says whether the id still named it (its queued input can go).
    pub(crate) fn dispose_mark(&self, generation: u64, id: i64, serial: &str) -> DisposeMark {
        let key = term_key(generation, serial);
        let mut state = lock(&self.shared.state);
        let was_current = state.current.get(&(generation, id)) == Some(&key);
        if was_current {
            state.current.remove(&(generation, id));
        }
        if !state.terms.contains_key(&key) && !state.exited.contains_key(&key) {
            // Its create is still queued behind this id: it must spawn nothing.
            cancel(&mut state, key);
            return DisposeMark {
                kill: None,
                was_current,
            };
        }
        let kill = match state.terms.get_mut(&key) {
            Some(term) if term.pid.is_none() => {
                term.kill_requested = true;
                None
            }
            Some(_) => Some(key),
            None => None,
        };
        DisposeMark { kill, was_current }
    }

    /// Every live terminal of `generation` taken off the live list (memory only), to kill, with
    /// its id.
    pub(crate) fn dispose_all_mark(&self, generation: u64) -> Vec<(String, i64)> {
        let mut state = lock(&self.shared.state);
        state.current.retain(|(g, _), _| *g != generation);
        let mut keys = Vec::new();
        for (key, term) in &mut state.terms {
            if term.generation != generation {
                continue;
            }
            if term.pid.is_none() {
                term.kill_requested = true;
            } else {
                keys.push((key.clone(), term.id));
            }
        }
        keys
    }

    /// Whether the terminal named by `key` has not exited yet.
    pub(crate) fn is_live(&self, key: &str) -> bool {
        lock(&self.shared.state).terms.contains_key(key)
    }

    /// Kills a terminal and its process tree (blocking).
    pub(crate) fn kill(&self, key: &str) {
        self.request(&json!({"op": "kill", "sessionId": key}), None);
        #[cfg(windows)]
        {
            let job = lock(&self.shared.state)
                .terms
                .get_mut(key)
                .and_then(|term| term.job.take());
            drop(job);
        }
    }

    /// Ends the terminal whose input queue overflowed, with [`INPUT_OVERFLOW`] (blocking).
    pub(crate) fn overflow(&self, generation: u64, id: i64) {
        let key = {
            let mut state = lock(&self.shared.state);
            let Some(key) = state.current.get(&(generation, id)).cloned() else {
                return;
            };
            if let Some(term) = state.terms.get_mut(&key) {
                term.error = Some(INPUT_OVERFLOW);
                term.kill_requested = true;
            }
            key
        };
        self.kill(&key);
    }

    /// Refuses `generation` from now on (memory only); returns its terminals to kill.
    pub(crate) fn close_mark(&self, generation: u64) -> Vec<String> {
        let mut state = lock(&self.shared.state);
        state.closed.insert(generation);
        state.current.retain(|(g, _), _| *g != generation);
        let mut keys = Vec::new();
        for (key, term) in &mut state.terms {
            if term.generation == generation {
                term.kill_requested = true;
                if term.pid.is_some() {
                    keys.push(key.clone());
                }
            }
        }
        state
            .exited
            .retain(|_, exited| exited.generation != generation);
        let State {
            exited,
            exited_order,
            ..
        } = &mut *state;
        exited_order.retain(|key| exited.contains_key(key));
        let prefix = term_key(generation, "");
        state.cancelled.retain(|key| !key.starts_with(&prefix));
        let State {
            cancelled,
            cancelled_order,
            ..
        } = &mut *state;
        cancelled_order.retain(|key| cancelled.contains(key));
        keys
    }

    /// Closes `generation`: refuses it from now on and kills its terminals (blocking).
    #[cfg(test)]
    pub(crate) fn close_generation(&self, generation: u64) {
        for key in self.close_mark(generation) {
            self.kill(&key);
        }
    }

    /// `{live: [{id, serial, pid}], exited: [{id, serial, exitCode, error}]}` of `generation`.
    pub(crate) fn list(&self, generation: u64) -> Value {
        let state = lock(&self.shared.state);
        let live: Vec<Value> = state
            .terms
            .values()
            .filter(|term| term.generation == generation)
            .map(|term| json!({"id": term.id, "serial": term.serial, "pid": term.pid}))
            .collect();
        let exited: Vec<Value> = state
            .exited_order
            .iter()
            .filter_map(|key| state.exited.get(key))
            .filter(|exited| exited.generation == generation)
            .map(|exited| {
                let mut status = exit_status(exited);
                status["id"] = json!(exited.id);
                status["serial"] = json!(exited.serial);
                status
            })
            .collect();
        json!({"live": live, "exited": exited})
    }

    /// Sends one request to the host and returns its reply (the host answers before returning).
    fn request(&self, request: &Value, snapshot_of: Option<String>) -> Value {
        let id = format!("r{}", self.next_request.fetch_add(1, Ordering::Relaxed));
        lock(&self.shared.replies).insert(
            id.clone(),
            Pending {
                key: snapshot_of,
                reply: None,
            },
        );
        let mut line = request.clone();
        line["id"] = json!(id);
        let control = self.host.handle_line(&line.to_string());
        debug_assert_eq!(control, Control::Continue);
        lock(&self.shared.replies)
            .remove(&id)
            .and_then(|pending| pending.reply)
            .unwrap_or(Value::Null)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.host.dispose();
    }
}

fn ticket_generation(key: &str) -> u64 {
    key.split_once(':')
        .and_then(|(generation, _)| generation.parse().ok())
        .unwrap_or(u64::MAX)
}

fn exit_status(exited: &Exited) -> Value {
    let mut status = json!({"exitCode": exited.exit_code});
    if let Some(error) = exited.error {
        status["error"] = json!(error);
    }
    status
}

/// Receives the host's frames, one JSON object per line.
struct Sink {
    shared: Arc<Shared>,
    line: Vec<u8>,
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.line.extend_from_slice(buf);
        while let Some(end) = self.line.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.line.drain(..=end).collect();
            if let Ok(frame) = serde_json::from_slice::<Value>(&line) {
                self.shared.frame(frame);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn frame(&self, frame: Value) {
        match frame["type"].as_str() {
            Some("data") => self.data(&frame),
            Some("exit") => self.exit(&frame),
            _ => self.reply(frame),
        }
    }

    fn data(&self, frame: &Value) {
        let Some(key) = frame["sessionId"].as_str() else {
            return;
        };
        let Some(text) = frame["data"]
            .as_str()
            .and_then(|data| STANDARD.decode(data).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            return;
        };
        let out = {
            let mut state = lock(&self.state);
            let Some(term) = state.terms.get_mut(key) else {
                return;
            };
            term.offset += text.len() as u64;
            (term.generation, term.id, term.serial.clone(), term.offset)
        };
        let (generation, id, serial, offset) = out;
        self.outlet.data(
            generation,
            &json!({"id": id, "serial": serial, "data": text, "offset": offset}),
        );
    }

    fn exit(&self, frame: &Value) {
        let Some(key) = frame["sessionId"].as_str() else {
            return;
        };
        let exit_code = frame["exitCode"].as_u64().unwrap_or(1);
        let ended = {
            let mut state = lock(&self.state);
            let Some(term) = state.terms.remove(key) else {
                return;
            };
            if state
                .current
                .get(&(term.generation, term.id))
                .is_some_and(|k| k == key)
            {
                state.current.remove(&(term.generation, term.id));
            }
            if !state.closed.contains(&term.generation) {
                remember_exit(&mut state, key, &term, exit_code);
            }
            term
        };
        let mut status = json!({"id": ended.id, "serial": ended.serial, "exitCode": exit_code});
        if let Some(error) = ended.error {
            status["error"] = json!(error);
        }
        let generation = ended.generation;
        // Dropping the term drops its job: whatever the process left behind dies with it.
        drop(ended);
        self.outlet.exit(generation, &status);
    }

    fn reply(&self, mut frame: Value) {
        let Some(id) = frame["id"].as_str().map(str::to_owned) else {
            return;
        };
        let mut replies = lock(&self.replies);
        let Some(pending) = replies.get_mut(&id) else {
            return;
        };
        if let Some(key) = &pending.key {
            let offset = lock(&self.state).terms.get(key).map(|term| term.offset);
            frame["offset"] = json!(offset);
        }
        pending.reply = Some(frame);
    }
}

fn remember_exit(state: &mut State, key: &str, term: &Term, exit_code: u64) {
    state.exited.insert(
        key.to_owned(),
        Exited {
            generation: term.generation,
            id: term.id,
            serial: term.serial.clone(),
            exit_code,
            error: term.error,
        },
    );
    state.exited_order.push_back(key.to_owned());
    while state.exited_order.len() > EXITED_KEPT {
        if let Some(oldest) = state.exited_order.pop_front() {
            state.exited.remove(&oldest);
        }
    }
}
