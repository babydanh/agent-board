//! PTY sessions behind the NDJSON protocol of `server/src/company/ptyHost.ts`.
//!
//! Requests arrive one per line (`{id, op, ...}`) and are answered one per line
//! in the same order; PTY output and exits are pushed as `data` / `exit`
//! events. Frames are structured and the executable and argv are passed
//! through verbatim, so nothing a user types is ever parsed by a shell. Field
//! names, field order, error codes and messages match the Node helper, which
//! `ptyClient.ts` keeps talking to unchanged.
//!
//! Each PTY is mirrored into a [`TermMirror`] so a client attaching late gets a
//! serialized screen. A data frame is written while the mirror lock is held
//! and after its bytes were parsed, and a snapshot is taken and answered under
//! the same lock, so a snapshot holds exactly the output sent before it.

use std::collections::{BTreeMap, HashMap};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(windows)]
use crate::conpty as sys;
use crate::term_mirror::TermMirror;

/// Live PTY bound; the same as `COMPANY_PTY_CEILING` in `company/constants.ts`.
pub const PTY_CEILING: usize = 28;
/// After the child exits, output still in flight is drained until the PTY has
/// been quiet this long (`ConPTY` flushes its last frame after the exit).
const EXIT_QUIET: Duration = Duration::from_millis(150);
/// Upper bound on that drain, and on waiting for the reader once the PTY closed.
const EXIT_DRAIN_CAP: Duration = Duration::from_secs(2);
/// Input bytes one PTY keeps queued while its child does not read them; a `write` past it is
/// refused with `pty_input_overflow` (node-pty queues without bound).
pub const INPUT_QUEUE_CAP: usize = 1024 * 1024;

/// Where frames go: the helper's stdout, one JSON object per line.
pub type FrameSink = Box<dyn Write + Send>;

/// What the caller does after a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Keep reading requests.
    Continue,
    /// `dispose` was answered: exit.
    Exit,
}

/// `PtySpawnSpec` of `ptyHost.ts`.
#[derive(Debug, Deserialize)]
pub(crate) struct SpawnSpec {
    pub file: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    #[cfg_attr(
        not(unix),
        expect(dead_code, reason = "ConPTY has no TERM; node-pty ignores it too")
    )]
    pub term: String,
    /// Start the child inside its own kill-on-close job (Windows), assigned before it runs;
    /// killing the PTY then kills everything it started. Off for the Node helper's clients.
    #[serde(default)]
    #[cfg_attr(
        not(windows),
        expect(
            dead_code,
            reason = "on Unix the PTY's session leader takes its process group down"
        )
    )]
    pub contain: bool,
}

/// A failed request: `errorCode` and the message `String(err)` gives in Node.
#[derive(Debug)]
struct HostError {
    code: &'static str,
    message: String,
}

impl HostError {
    /// A `HostError` of `ptyHost.ts`: the client reacts to its code.
    fn host(code: &'static str, message: &str) -> Self {
        Self {
            code,
            message: format!("HostError: {message}"),
        }
    }

    /// Anything else (bad fields, OS errors): `pty_request_failed`.
    fn failed(message: impl std::fmt::Display) -> Self {
        Self {
            code: "pty_request_failed",
            message: format!("Error: {message}"),
        }
    }
}

/// Success reply; `None` fields are left out like in the Node helper.
#[derive(Serialize)]
struct OkFrame<'a> {
    id: &'a str,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(rename = "imageName", skip_serializing_if = "Option::is_none")]
    image_name: Option<String>,
}

impl<'a> OkFrame<'a> {
    fn plain(id: &'a str) -> Self {
        Self {
            id,
            ok: true,
            snapshot: None,
            pid: None,
            image_name: None,
        }
    }
}

#[derive(Serialize)]
struct ErrFrame<'a> {
    id: &'a str,
    ok: bool,
    #[serde(rename = "errorCode")]
    error_code: &'a str,
    message: &'a str,
}

#[derive(Serialize)]
struct DataEvent<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(rename = "sessionId")]
    session_id: &'a str,
    data: String,
}

/// `signal` is never sent: node-pty has none on Windows, and portable-pty
/// reports a signal only by name on Unix.
#[derive(Serialize)]
struct ExitEvent<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(rename = "sessionId")]
    session_id: &'a str,
    #[serde(rename = "exitCode")]
    exit_code: u32,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The session table, shared with each session's threads.
struct Shared {
    out: Mutex<FrameSink>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    ceiling: usize,
}

impl Shared {
    /// Writes one frame. A broken stdout means the server is gone; the stdin
    /// EOF that follows ends the helper, so the error is dropped here.
    fn emit(&self, frame: &impl Serialize) {
        let Ok(mut line) = serde_json::to_vec(frame) else {
            return;
        };
        line.push(b'\n');
        let mut out = lock(&self.out);
        let _ = out.write_all(&line).and_then(|()| out.flush());
    }

    fn session(&self, session_id: &str) -> Result<Arc<Session>, HostError> {
        lock(&self.sessions)
            .get(session_id)
            .cloned()
            .ok_or_else(|| {
                HostError::host(
                    "pty_session_missing",
                    &format!("Unknown PTY session: {session_id}"),
                )
            })
    }

    /// Drops the table entry only if it is still this session: a new PTY may
    /// already use the id of one that was killed.
    fn forget(&self, session_id: &str, session: &Arc<Session>) {
        let mut sessions = lock(&self.sessions);
        if sessions
            .get(session_id)
            .is_some_and(|live| Arc::ptr_eq(live, session))
        {
            sessions.remove(session_id);
        }
    }
}

/// One PTY: its mirror, input queue, resize handle and killer.
struct Session {
    mirror: Mutex<Mirror>,
    /// Dropping it closes the PTY (on Windows the pseudo console), which is
    /// what lets the reader see EOF after the child exited.
    pty: Mutex<Option<sys::Pty>>,
    /// Writes go through a queue so a child that stops reading its input
    /// cannot stall the request loop; the queue is bounded by [`INPUT_QUEUE_CAP`].
    input: InputQueue,
    killer: sys::Killer,
    last_output: Mutex<Instant>,
    /// The job the child started in; killing the PTY kills the job's processes too.
    #[cfg(windows)]
    job: Option<crate::job::KillOnCloseJob>,
}

impl Session {
    /// Kills the child and, when it runs in a job, everything it started.
    fn kill(&self) {
        self.killer.kill();
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.terminate();
        }
    }
}

/// The request loop's side of a PTY's input.
struct InputQueue {
    tx: Sender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
    cap: usize,
}

/// The input thread's side: what it takes no longer counts against the cap.
struct InputFeed {
    rx: Receiver<Vec<u8>>,
    queued: Arc<AtomicUsize>,
}

fn input_queue(cap: usize) -> (InputQueue, InputFeed) {
    let (tx, rx) = mpsc::channel();
    let queued = Arc::new(AtomicUsize::new(0));
    let feed = InputFeed {
        rx,
        queued: Arc::clone(&queued),
    };
    (InputQueue { tx, queued, cap }, feed)
}

impl InputQueue {
    /// Queues `bytes`, or refuses them when the queue would pass its cap.
    fn push(&self, bytes: Vec<u8>) -> Result<(), HostError> {
        let len = bytes.len();
        let before = self.queued.fetch_add(len, Ordering::SeqCst);
        if before.saturating_add(len) > self.cap {
            self.queued.fetch_sub(len, Ordering::SeqCst);
            return Err(HostError::host(
                "pty_input_overflow",
                &format!("PTY input queue is full ({} bytes).", self.cap),
            ));
        }
        // A closed queue means the PTY is going away; its exit event follows.
        if self.tx.send(bytes).is_err() {
            self.queued.fetch_sub(len, Ordering::SeqCst);
        }
        Ok(())
    }
}

impl InputFeed {
    fn recv(&self) -> Option<Vec<u8>> {
        let bytes = self.rx.recv().ok()?;
        self.queued.fetch_sub(bytes.len(), Ordering::SeqCst);
        Some(bytes)
    }
}

struct Mirror {
    term: TermMirror,
    decoder: Utf8Stream,
    exited: bool,
}

/// The helper: a table of live PTYs driven by request lines.
pub struct PtyHost {
    shared: Arc<Shared>,
}

impl PtyHost {
    /// A host bounded by [`PTY_CEILING`] that writes its frames to `out`.
    #[must_use]
    pub fn new(out: FrameSink) -> Self {
        Self::with_ceiling(out, PTY_CEILING)
    }

    /// A host with another live PTY bound.
    #[must_use]
    pub fn with_ceiling(out: FrameSink, ceiling: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                out: Mutex::new(out),
                sessions: Mutex::new(HashMap::new()),
                ceiling,
            }),
        }
    }

    /// Handles one request line and writes its reply. Lines that are not a
    /// `{id: string, op: string}` object get no reply, like in the Node helper.
    #[must_use]
    pub fn handle_line(&self, line: &str) -> Control {
        let Ok(request) = serde_json::from_str::<Value>(line) else {
            return Control::Continue;
        };
        let (Some(id), Some(op)) = (request["id"].as_str(), request["op"].as_str()) else {
            return Control::Continue;
        };
        match self.dispatch(id, op, &request) {
            Ok(Some(frame)) => self.shared.emit(&frame),
            Ok(None) => {}
            Err(err) => self.shared.emit(&ErrFrame {
                id,
                ok: false,
                error_code: err.code,
                message: &err.message,
            }),
        }
        if op == "dispose" {
            Control::Exit
        } else {
            Control::Continue
        }
    }

    /// Kills every live PTY.
    pub fn dispose(&self) {
        let sessions: Vec<_> = lock(&self.shared.sessions).drain().collect();
        for (_, session) in sessions {
            session.kill();
        }
    }

    /// The reply to send, or `None` when the op already sent it.
    fn dispatch<'a>(
        &self,
        id: &'a str,
        op: &str,
        request: &Value,
    ) -> Result<Option<OkFrame<'a>>, HostError> {
        match op {
            "spawn" => {
                let session_id = field::<String>(request, "sessionId")?;
                let spec = field::<SpawnSpec>(request, "spec")?;
                let pid = self.spawn(&session_id, &spec)?;
                Ok(Some(OkFrame {
                    pid: Some(pid),
                    image_name: Some(image_name(&spec.file).to_owned()),
                    ..OkFrame::plain(id)
                }))
            }
            "write" => {
                let session = self
                    .shared
                    .session(&field::<String>(request, "sessionId")?)?;
                let data = field::<String>(request, "data")?;
                session.input.push(data.into_bytes())?;
                Ok(Some(OkFrame::plain(id)))
            }
            "resize" => {
                let session = self
                    .shared
                    .session(&field::<String>(request, "sessionId")?)?;
                resize(&session, field(request, "cols")?, field(request, "rows")?)?;
                Ok(Some(OkFrame::plain(id)))
            }
            "kill" => {
                self.kill(&field::<String>(request, "sessionId")?);
                Ok(Some(OkFrame::plain(id)))
            }
            "snapshot" => {
                let session = self
                    .shared
                    .session(&field::<String>(request, "sessionId")?)?;
                self.answer_snapshot(id, &session);
                Ok(None)
            }
            "dispose" => {
                self.dispose();
                Ok(Some(OkFrame::plain(id)))
            }
            // The Node helper answers an op it does not know with a bare ok.
            _ => Ok(Some(OkFrame::plain(id))),
        }
    }

    /// Serializes and answers under the mirror lock, so no data frame can be
    /// written between the screen being read and the reply.
    fn answer_snapshot(&self, id: &str, session: &Session) {
        let mut mirror = lock(&session.mirror);
        let snapshot = STANDARD.encode(mirror.term.snapshot());
        self.shared.emit(&OkFrame {
            snapshot: Some(snapshot),
            ..OkFrame::plain(id)
        });
    }

    fn kill(&self, session_id: &str) {
        // Already gone: killing a dead PTY is a no-op.
        let Some(session) = lock(&self.shared.sessions).remove(session_id) else {
            return;
        };
        session.kill();
    }

    fn spawn(&self, session_id: &str, spec: &SpawnSpec) -> Result<u32, HostError> {
        let mut sessions = lock(&self.shared.sessions);
        if sessions.contains_key(session_id) {
            return Err(HostError::host(
                "pty_session_exists",
                &format!("Session already exists: {session_id}"),
            ));
        }
        if sessions.len() >= self.shared.ceiling {
            return Err(HostError::host(
                "pty_capacity_reached",
                &format!("Refusing to exceed {} live PTYs.", self.shared.ceiling),
            ));
        }
        check_size(spec.cols, spec.rows)?;
        let spawned = sys::spawn(spec).map_err(HostError::failed)?;
        let pid = spawned.pid;
        let session = start_session(spawned, spec, &self.shared, session_id);
        sessions.insert(session_id.to_owned(), session);
        Ok(pid)
    }
}

/// Builds the session and starts its output, input and exit threads.
fn start_session(
    spawned: sys::Spawned,
    spec: &SpawnSpec,
    shared: &Arc<Shared>,
    session_id: &str,
) -> Arc<Session> {
    let (input, queue) = input_queue(INPUT_QUEUE_CAP);
    let session = Arc::new(Session {
        mirror: Mutex::new(Mirror {
            term: TermMirror::new(spec.cols, spec.rows),
            decoder: Utf8Stream::default(),
            exited: false,
        }),
        pty: Mutex::new(Some(spawned.pty)),
        input,
        killer: spawned.child.killer(),
        last_output: Mutex::new(Instant::now()),
        #[cfg(windows)]
        job: spawned.job,
    });
    // The output thread holds `output_alive`; its drop tells the exit waiter it ended.
    let (output_alive, output_ended) = mpsc::channel::<()>();
    let id = session_id.to_owned();
    let reader = spawned.reader;
    thread::spawn({
        let (shared, session, id) = (Arc::clone(shared), Arc::clone(&session), id.clone());
        move || {
            pump_output(&shared, &session, &id, reader);
            drop(output_alive);
        }
    });
    let writer = spawned.writer;
    thread::spawn(move || pump_input(&queue, writer));
    let child = spawned.child;
    thread::spawn({
        let (shared, session) = (Arc::clone(shared), Arc::clone(&session));
        move || await_exit(&shared, &session, &id, child, &output_ended)
    });
    session
}

fn field<T: for<'de> Deserialize<'de>>(request: &Value, key: &str) -> Result<T, HostError> {
    T::deserialize(&request[key]).map_err(|err| HostError::failed(format!("{key}: {err}")))
}

/// Widest PTY the host starts or resizes to.
const MAX_COLS: u16 = 1000;
/// Tallest PTY the host starts or resizes to.
const MAX_ROWS: u16 = 500;

/// The mirror allocates cols x rows cells per screen, so an unbounded size
/// (65535 x 65535 is over 100 GB) would abort the host and every PTY in it.
fn check_size(cols: u16, rows: u16) -> Result<(), HostError> {
    if cols == 0 || rows == 0 {
        return Err(HostError::failed(
            "resizing must be done using positive cols and rows",
        ));
    }
    if cols > MAX_COLS || rows > MAX_ROWS {
        return Err(HostError::failed(format!(
            "cols and rows must not exceed {MAX_COLS} and {MAX_ROWS}"
        )));
    }
    Ok(())
}

fn resize(session: &Session, cols: u16, rows: u16) -> Result<(), HostError> {
    check_size(cols, rows)?;
    if let Some(pty) = lock(&session.pty).as_ref() {
        pty.resize(cols, rows).map_err(HostError::failed)?;
    }
    lock(&session.mirror).term.resize(cols, rows);
    Ok(())
}

/// `path.basename` of the requested executable, as the Node helper reports it.
fn image_name(file: &str) -> &str {
    let is_separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    let trimmed = file.trim_end_matches(is_separator);
    trimmed.rsplit(is_separator).next().unwrap_or(trimmed)
}

/// Reads PTY output, feeds the mirror and pushes `data` events.
fn pump_output(
    shared: &Shared,
    session: &Session,
    session_id: &str,
    mut reader: Box<dyn Read + Send>,
) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let read = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        *lock(&session.last_output) = Instant::now();
        let mut mirror = lock(&session.mirror);
        let text = mirror.decoder.decode(&buf[..read]);
        publish(shared, &mut mirror, session_id, &text);
    }
    let mut mirror = lock(&session.mirror);
    let tail = mirror.decoder.finish();
    publish(shared, &mut mirror, session_id, &tail);
}

/// Parses `text` into the mirror, then sends it; nothing is sent after the exit.
fn publish(shared: &Shared, mirror: &mut Mirror, session_id: &str, text: &str) {
    if text.is_empty() || mirror.exited {
        return;
    }
    mirror.term.feed(text.as_bytes());
    // Base64 like the Node helper: the browser decodes it to bytes.
    shared.emit(&DataEvent {
        kind: "data",
        session_id,
        data: STANDARD.encode(text),
    });
}

fn pump_input(queue: &InputFeed, mut writer: Box<dyn Write + Send>) {
    while let Some(bytes) = queue.recv() {
        if writer
            .write_all(&bytes)
            .and_then(|()| writer.flush())
            .is_err()
        {
            break;
        }
    }
}

/// Waits for the child, drains its last output, closes the PTY and sends `exit`.
fn await_exit(
    shared: &Shared,
    session: &Arc<Session>,
    session_id: &str,
    child: sys::Child,
    output_ended: &Receiver<()>,
) {
    let exit_code = child.wait().unwrap_or(1);
    *lock(&session.last_output) = Instant::now();
    drain(session, output_ended);
    // Closing the pseudo console flushes and ends the output pipe (ConPTY).
    drop(lock(&session.pty).take());
    let _ = output_ended.recv_timeout(EXIT_DRAIN_CAP);
    shared.forget(session_id, session);
    let mut mirror = lock(&session.mirror);
    mirror.exited = true;
    shared.emit(&ExitEvent {
        kind: "exit",
        session_id,
        exit_code,
    });
}

/// Returns once the reader finished or the PTY was quiet for [`EXIT_QUIET`].
fn drain(session: &Session, output_ended: &Receiver<()>) {
    let deadline = Instant::now() + EXIT_DRAIN_CAP;
    loop {
        let idle = lock(&session.last_output).elapsed();
        let Some(wait) = EXIT_QUIET.checked_sub(idle) else {
            return;
        };
        if Instant::now() >= deadline {
            return;
        }
        match output_ended.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The Unix PTY through portable-pty, with the same surface as `conpty`.
#[cfg(unix)]
mod sys {
    use std::io::{self, Read, Write};
    use std::sync::Mutex;

    use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

    use super::{SpawnSpec, lock};

    /// `TERM` when the spec names none; `COMPANY_TERMINAL_NAME` in `company/constants.ts`.
    const DEFAULT_TERM: &str = "xterm-256color";

    pub(crate) struct Spawned {
        pub pid: u32,
        pub reader: Box<dyn Read + Send>,
        pub writer: Box<dyn Write + Send>,
        pub pty: Pty,
        pub child: Child,
    }

    pub(crate) struct Pty(Box<dyn MasterPty + Send>);

    impl Pty {
        pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
            self.0.resize(size(cols, rows)).map_err(io::Error::other)
        }
    }

    pub(crate) struct Child(Box<dyn portable_pty::Child + Send + Sync>);

    impl Child {
        pub fn killer(&self) -> Killer {
            Killer(Mutex::new(self.0.clone_killer()))
        }

        pub fn wait(mut self) -> io::Result<u32> {
            self.0.wait().map(|status| status.exit_code())
        }
    }

    pub(crate) struct Killer(Mutex<Box<dyn ChildKiller + Send + Sync>>);

    impl Killer {
        pub fn kill(&self) {
            let _ = lock(&self.0).kill();
        }
    }

    fn size(cols: u16, rows: u16) -> PtySize {
        PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        }
    }

    pub(crate) fn spawn(spec: &SpawnSpec) -> io::Result<Spawned> {
        let pair = native_pty_system()
            .openpty(size(spec.cols, spec.rows))
            .map_err(io::Error::other)?;
        let child = pair
            .slave
            .spawn_command(command(spec))
            .map_err(io::Error::other)?;
        // The parent must not keep the slave side open, or the reader never sees EOF.
        drop(pair.slave);
        let ends = (|| {
            let pid = child
                .process_id()
                .ok_or_else(|| io::Error::other("no child pid"))?;
            let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
            let writer = pair.master.take_writer().map_err(io::Error::other)?;
            Ok((pid, reader, writer))
        })();
        let (pid, reader, writer) = match ends {
            Ok(ends) => ends,
            Err(err) => {
                let _ = child.clone_killer().kill();
                return Err(err);
            }
        };
        Ok(Spawned {
            pid,
            reader,
            writer,
            pty: Pty(pair.master),
            child: Child(child),
        })
    }

    /// The command node-pty would run: exactly this file, argv, cwd and env,
    /// with `TERM` from the spec as node-pty sets it on Unix.
    fn command(spec: &SpawnSpec) -> CommandBuilder {
        let mut cmd = CommandBuilder::new(&spec.file);
        cmd.args(&spec.args);
        cmd.env_clear();
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }
        let term = if spec.term.is_empty() {
            DEFAULT_TERM
        } else {
            &spec.term
        };
        cmd.env("TERM", term);
        cmd.cwd(&spec.cwd);
        cmd
    }
}

/// UTF-8 decoding across reads, like node-pty's string decoder: a character
/// split between two reads is held back, invalid bytes become U+FFFD.
#[derive(Default)]
struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    fn decode(&mut self, input: &[u8]) -> String {
        let mut bytes = std::mem::take(&mut self.pending);
        bytes.extend_from_slice(input);
        let mut out = String::with_capacity(bytes.len());
        let mut start = 0;
        while start < bytes.len() {
            match std::str::from_utf8(&bytes[start..]) {
                Ok(valid) => {
                    out.push_str(valid);
                    start = bytes.len();
                }
                Err(err) => {
                    let end = start + err.valid_up_to();
                    out.push_str(std::str::from_utf8(&bytes[start..end]).unwrap_or_default());
                    let Some(invalid) = err.error_len() else {
                        // An unfinished character at the end: wait for the rest.
                        start = end;
                        break;
                    };
                    out.push(char::REPLACEMENT_CHARACTER);
                    start = end + invalid;
                }
            }
        }
        self.pending = bytes.split_off(start);
        out
    }

    /// Ends the stream: an unfinished character becomes U+FFFD.
    fn finish(&mut self) -> String {
        if std::mem::take(&mut self.pending).is_empty() {
            String::new()
        } else {
            char::REPLACEMENT_CHARACTER.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{self, Write};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::{Duration, Instant};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::{Value, json};

    use super::{Control, PtyHost, Utf8Stream, input_queue};

    /// Every wait below ends on a real frame; this only turns a hang into a failure.
    const FRAME_TIMEOUT: Duration = Duration::from_secs(20);

    /// Collects the host's stdout and hands over one line per frame.
    struct LineSink {
        tx: Sender<String>,
        pending: Vec<u8>,
    }

    impl Write for LineSink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.pending.extend_from_slice(buf);
            while let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=end).collect();
                let _ = self
                    .tx
                    .send(String::from_utf8_lossy(&line[..end]).into_owned());
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn host(ceiling: usize) -> (PtyHost, Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        let sink = LineSink {
            tx,
            pending: Vec::new(),
        };
        (PtyHost::with_ceiling(Box::new(sink), ceiling), rx)
    }

    fn next_line(rx: &Receiver<String>) -> String {
        rx.recv_timeout(FRAME_TIMEOUT)
            .unwrap_or_else(|_| panic!("no frame within {FRAME_TIMEOUT:?}"))
    }

    /// Reads frames until `done` accepts one; returns the decoded output seen on the way.
    fn read_until(
        rx: &Receiver<String>,
        mut done: impl FnMut(&Value, &str) -> bool,
    ) -> (Value, String) {
        let deadline = Instant::now() + FRAME_TIMEOUT;
        let mut output = String::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = rx
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("timed out; output so far: {output:?}"));
            let frame: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            if frame["type"] == "data" {
                output.push_str(&decode(&frame["data"]));
            }
            if done(&frame, &output) {
                return (frame, output);
            }
        }
    }

    fn decode(value: &Value) -> String {
        let bytes = STANDARD
            .decode(value.as_str().unwrap_or_default())
            .unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn env() -> BTreeMap<String, String> {
        std::env::vars().collect()
    }

    fn spawn_line(id: &str, session: &str, file: &str, args: &[&str]) -> String {
        json!({
            "id": id,
            "op": "spawn",
            "sessionId": session,
            "spec": {
                "file": file,
                "args": args,
                "cwd": std::env::temp_dir(),
                "env": env(),
                "cols": 80,
                "rows": 24,
                "term": "xterm-256color",
            },
        })
        .to_string()
    }

    /// An interactive shell that stays up until killed.
    fn shell() -> (String, Vec<&'static str>) {
        if cfg!(windows) {
            (
                std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()),
                vec!["/d"],
            )
        } else {
            ("/bin/sh".into(), vec!["-i"])
        }
    }

    /// A shell running one script, then exiting.
    fn script(body: &str) -> (String, Vec<String>) {
        if cfg!(windows) {
            let (file, _) = shell();
            (file, vec!["/d".into(), "/c".into(), body.into()])
        } else {
            ("/bin/sh".into(), vec!["-c".into(), body.into()])
        }
    }

    fn spawn_script(host: &PtyHost, id: &str, session: &str, body: &str) {
        let (file, args) = script(body);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let _ = host.handle_line(&spawn_line(id, session, &file, &args));
    }

    fn spawn_shell(host: &PtyHost, id: &str, session: &str) {
        let (file, args) = shell();
        let _ = host.handle_line(&spawn_line(id, session, &file, &args));
    }

    fn reply(rx: &Receiver<String>, id: &str) -> Value {
        read_until(rx, |frame, _| frame["id"] == id).0
    }

    /// The digits after `pid=`, once something else follows them.
    fn printed_pid(output: &str) -> Option<String> {
        let rest = &output[output.find("pid=")? + 4..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (!digits.is_empty() && rest.len() > digits.len()).then_some(digits)
    }

    #[test]
    fn spawn_should_report_the_real_child_pid_and_the_image_name() {
        let (host, rx) = host(4);
        let (file, args) = if cfg!(windows) {
            (
                "powershell.exe".to_owned(),
                vec![
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Write-Output ('pid=' + $PID); Start-Sleep 20",
                ],
            )
        } else {
            ("/bin/sh".to_owned(), vec!["-c", "echo pid=$$; sleep 20"])
        };

        let _ = host.handle_line(&spawn_line("1", "s", &file, &args));
        let spawned = reply(&rx, "1");
        let (_, output) = read_until(&rx, |_, out| printed_pid(out).is_some());
        let printed = printed_pid(&output).unwrap_or_default();
        host.dispose();

        assert_eq!(
            (
                spawned["ok"].clone(),
                spawned["pid"].to_string(),
                spawned["imageName"].clone()
            ),
            (
                json!(true),
                printed,
                json!(if cfg!(windows) {
                    "powershell.exe"
                } else {
                    "sh"
                })
            )
        );
    }

    #[test]
    fn spawn_should_refuse_a_session_id_that_is_already_live() {
        let (host, rx) = host(4);
        spawn_shell(&host, "1", "s");
        let _ = reply(&rx, "1");

        spawn_shell(&host, "2", "s");
        let refused = read_until(&rx, |frame, _| frame["id"] == "2").0;
        host.dispose();

        assert_eq!(
            refused,
            json!({"id": "2", "ok": false, "errorCode": "pty_session_exists", "message": "HostError: Session already exists: s"})
        );
    }

    #[test]
    fn spawn_should_refuse_more_live_ptys_than_the_ceiling() {
        let (host, rx) = host(1);
        spawn_shell(&host, "1", "a");
        let _ = reply(&rx, "1");

        spawn_shell(&host, "2", "b");
        let refused = reply(&rx, "2");
        host.dispose();

        assert_eq!(refused["errorCode"], "pty_capacity_reached");
        assert_eq!(
            refused["message"],
            "HostError: Refusing to exceed 1 live PTYs."
        );
    }

    #[test]
    fn spawn_without_a_spec_should_fail_with_the_generic_code() {
        let (host, rx) = host(4);

        let _ = host.handle_line(r#"{"id":"b","op":"spawn","sessionId":"s"}"#);

        assert_eq!(reply(&rx, "b")["errorCode"], "pty_request_failed");
    }

    #[test]
    fn write_should_reach_the_child_and_the_snapshot_should_hold_its_echo() {
        let (host, rx) = host(4);
        spawn_shell(&host, "1", "s");
        let _ = reply(&rx, "1");

        let _ = host.handle_line(
            r#"{"id":"2","op":"write","sessionId":"s","data":"echo pty-round-trip\r"}"#,
        );
        let written = reply(&rx, "2");
        let _ = read_until(&rx, |_, out| out.matches("pty-round-trip").count() >= 2);
        let _ = host.handle_line(r#"{"id":"3","op":"snapshot","sessionId":"s"}"#);
        let snapshot = reply(&rx, "3");
        host.dispose();

        assert_eq!(written, json!({"id": "2", "ok": true}));
        assert!(
            decode(&snapshot["snapshot"]).contains("pty-round-trip"),
            "{snapshot}"
        );
    }

    #[test]
    fn exit_should_follow_the_last_output_and_forget_the_session() {
        let (host, rx) = host(4);

        spawn_script(&host, "1", "s", "echo last-words&& exit 3");
        let (exit, output) = read_until(&rx, |frame, _| frame["type"] == "exit");
        let _ = host.handle_line(r#"{"id":"2","op":"snapshot","sessionId":"s"}"#);
        let after = reply(&rx, "2");

        assert!(output.contains("last-words"), "{output:?}");
        assert_eq!(
            exit,
            json!({"type": "exit", "sessionId": "s", "exitCode": 3})
        );
        assert_eq!(after["errorCode"], "pty_session_missing");
    }

    #[test]
    fn kill_should_end_the_child_and_report_its_exit() {
        let (host, rx) = host(4);
        spawn_shell(&host, "1", "s");
        let _ = reply(&rx, "1");

        let _ = host.handle_line(r#"{"id":"2","op":"kill","sessionId":"s"}"#);
        let killed = reply(&rx, "2");
        let (exit, _) = read_until(&rx, |frame, _| frame["type"] == "exit");

        assert_eq!(killed, json!({"id": "2", "ok": true}));
        assert_eq!(exit["sessionId"], "s");
    }

    #[test]
    fn resize_beyond_the_size_limit_should_fail_and_keep_the_session() {
        let (host, rx) = host(4);
        spawn_shell(&host, "1", "s");
        let _ = reply(&rx, "1");

        let _ =
            host.handle_line(r#"{"id":"2","op":"resize","sessionId":"s","cols":1001,"rows":24}"#);
        let wide = reply(&rx, "2");
        let _ =
            host.handle_line(r#"{"id":"3","op":"resize","sessionId":"s","cols":80,"rows":501}"#);
        let tall = reply(&rx, "3");
        let _ =
            host.handle_line(r#"{"id":"4","op":"resize","sessionId":"s","cols":1000,"rows":500}"#);
        let largest = reply(&rx, "4");
        host.dispose();

        assert_eq!(
            (
                wide["errorCode"].clone(),
                tall["errorCode"].clone(),
                largest
            ),
            (
                json!("pty_request_failed"),
                json!("pty_request_failed"),
                json!({"id": "4", "ok": true})
            )
        );
    }

    #[test]
    fn spawn_beyond_the_size_limit_should_fail_with_the_generic_code() {
        let (host, rx) = host(4);
        let (file, args) = shell();
        let mut line: Value = serde_json::from_str(&spawn_line("1", "s", &file, &args))
            .expect("spawn_line builds JSON");
        line["spec"]["rows"] = json!(501);

        let _ = host.handle_line(&line.to_string());

        assert_eq!(reply(&rx, "1")["errorCode"], "pty_request_failed");
    }

    #[test]
    fn a_request_for_an_unknown_session_should_name_it() {
        let (host, rx) = host(4);

        let _ = host.handle_line(r#"{"id":"w","op":"write","sessionId":"nope","data":"x"}"#);

        assert_eq!(
            next_line(&rx),
            r#"{"id":"w","ok":false,"errorCode":"pty_session_missing","message":"HostError: Unknown PTY session: nope"}"#
        );
    }

    #[test]
    fn kill_of_an_unknown_session_should_succeed() {
        let (host, rx) = host(4);

        let _ = host.handle_line(r#"{"id":"k","op":"kill","sessionId":"nope"}"#);

        assert_eq!(next_line(&rx), r#"{"id":"k","ok":true}"#);
    }

    #[test]
    fn lines_that_are_not_requests_should_get_no_reply() {
        let (host, rx) = host(4);

        for line in [
            "",
            "not json",
            "[]",
            "null",
            r#"{"op":"kill"}"#,
            r#"{"id":1,"op":"kill"}"#,
        ] {
            let _ = host.handle_line(line);
        }
        let _ = host.handle_line(r#"{"id":"u","op":"bogus"}"#);

        assert_eq!(next_line(&rx), r#"{"id":"u","ok":true}"#);
    }

    #[test]
    fn dispose_should_answer_then_ask_the_caller_to_exit() {
        let (host, rx) = host(4);
        spawn_shell(&host, "1", "s");
        let _ = reply(&rx, "1");

        let control = host.handle_line(r#"{"id":"d","op":"dispose"}"#);

        assert_eq!(
            (control, reply(&rx, "d")),
            (Control::Exit, json!({"id": "d", "ok": true}))
        );
    }

    #[test]
    fn decode_should_hold_a_split_character_until_it_completes() {
        let mut stream = Utf8Stream::default();
        let bytes = "ệ".as_bytes();

        let first = stream.decode(&bytes[..1]);
        let second = stream.decode(&bytes[1..]);

        assert_eq!((first.as_str(), second.as_str()), ("", "ệ"));
    }

    #[test]
    fn decode_should_replace_invalid_bytes() {
        let mut stream = Utf8Stream::default();

        assert_eq!(stream.decode(b"a\xffb"), "a\u{fffd}b");
    }

    #[test]
    fn finish_should_replace_an_unfinished_character() {
        let mut stream = Utf8Stream::default();
        let _ = stream.decode(&"ệ".as_bytes()[..2]);

        assert_eq!(stream.finish(), "\u{fffd}");
    }

    #[test]
    fn input_queue_should_refuse_bytes_past_its_cap_until_some_are_taken() {
        let (queue, feed) = input_queue(10);
        assert!(queue.push(vec![b'a'; 6]).is_ok());
        let refused = queue.push(vec![b'b'; 6]).err().map(|err| err.code);
        assert_eq!(refused, Some("pty_input_overflow"));
        assert_eq!(feed.recv().map(|bytes| bytes.len()), Some(6));
        assert!(queue.push(vec![b'c'; 6]).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_contained_spawn_should_start_inside_its_own_job() {
        let spec = super::SpawnSpec {
            file: crate::system::system_program("cmd.exe")
                .to_string_lossy()
                .into_owned(),
            args: vec!["/d".to_owned(), "/c".to_owned(), "exit 0".to_owned()],
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            env: env(),
            cols: 80,
            rows: 24,
            term: String::new(),
            contain: true,
        };
        let spawned = super::sys::spawn(&spec).expect("spawn");
        let inside = spawned
            .job
            .as_ref()
            .map(|job| job.contains(spawned.pid).expect("IsProcessInJob"));
        assert_eq!(inside, Some(true));
    }
}
