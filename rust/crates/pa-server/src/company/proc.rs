//! The processes a folder's OMP runs live in (`ptyClient.ts` + the PTY helper), hosted in this
//! process by [`pa_os::pty::PtyHost`] rather than by a helper child. Each child starts suspended
//! inside its own kill-on-close job (`contain`), so killing a PTY, or this board dying, takes
//! everything the child started with it; `ConPTY` gives it no console window. Argv only: the
//! executable and its arguments go to the OS verbatim, no shell parses them.
//!
//! Output is read with a bound: the host's reader threads hand each frame to a channel of
//! [`EVENT_BUFFER`] frames and wait while it is full, so a child that writes faster than the board
//! sends only waits on its own PTY.
//!
//! Scope: one port per open folder (Node: one PTY client per company runtime), made on the first
//! run start and dropped with the folder, which kills every PTY it still holds. The viewer half
//! ([`TerminalControl`], `TerminalControlPort` of `companyTerminalGateway.ts`) finds a run's PTY
//! by its key in one map per board process: a key is `<session uuid>:<epoch>`, unique in the
//! process, and the map holds weak references, so it never keeps a folder's host alive.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::io::Write;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};

use pa_os::pty::PtyHost;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::company::error::Failure;

/// Frames of PTY output and exits buffered before the reader threads wait.
pub const EVENT_BUFFER: usize = 256;

/// A boxed, sendable future.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// `PtySpawnSpec` of `ptyHost.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpawnSpec {
    /// Native executable; never a shell command.
    pub file: String,
    /// Arguments, passed verbatim.
    pub args: Vec<String>,
    /// Working directory.
    pub cwd: String,
    /// The whole environment of the child.
    pub env: BTreeMap<String, String>,
    /// Terminal width.
    pub cols: u16,
    /// Terminal height.
    pub rows: u16,
    /// `TERM`.
    pub term: String,
}

/// What a PTY tells its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortEvent {
    /// Output of the PTY `key`.
    Data {
        /// The PTY.
        key: String,
        /// Decoded output.
        data: String,
    },
    /// The child of `key` exited.
    Exit {
        /// The PTY.
        key: String,
        /// Its exit code.
        code: u32,
    },
}

/// The process host of one folder's runs (a fake one in tests).
pub trait ProcessPort: Send + Sync {
    /// Starts `spec` in a new PTY named `key`; the child's pid.
    fn spawn(&self, key: &str, spec: &SpawnSpec) -> BoxFuture<Result<u32, Failure>>;
    /// Kills the PTY `key` and everything its child started; an unknown key is ignored.
    fn kill(&self, key: &str) -> BoxFuture<()>;
}

/// Makes the port of one folder; its events go to the sender.
pub type PortFactory = Arc<dyn Fn(mpsc::Sender<PortEvent>) -> Arc<dyn ProcessPort> + Send + Sync>;

/// The production factory.
#[must_use]
pub fn pty_factory() -> PortFactory {
    Arc::new(|events| Arc::new(PtyPort::new(events)) as Arc<dyn ProcessPort>)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A request waiting for its reply; a snapshot names its PTY, so the reply can carry the seq.
struct Pending {
    tx: oneshot::Sender<Value>,
    snapshot_of: Option<String>,
}

type Replies = Arc<Mutex<HashMap<String, Pending>>>;
/// Output frames handed on per PTY key (the seq the run gives the last of them).
type Delivered = Arc<Mutex<HashMap<String, i64>>>;

/// The PTYs a viewer can reach, by key (scope: per board process).
static LIVE: LazyLock<Mutex<HashMap<String, Weak<Inner>>>> = LazyLock::new(Mutex::default);

/// A run's screen as a returning viewer gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// The framebuffer, base64.
    pub data: String,
    /// The seq of the last output frame the screen already shows: the run numbers its
    /// `terminalData` frames 1, 2, ... in the order the PTY wrote them, so a frame with a
    /// higher seq is newer than the screen.
    pub seq: i64,
}

/// What a viewer may do to a live run's PTY (`TerminalControlPort`): no spawn, no kill.
pub trait TerminalControl: Send + Sync {
    /// Writes the viewer's own keystrokes.
    fn write(&self, key: &str, data: &str) -> BoxFuture<Result<(), Failure>>;
    /// Resizes the PTY.
    fn resize(&self, key: &str, cols: u16, rows: u16) -> BoxFuture<Result<(), Failure>>;
    /// The screen now.
    fn snapshot(&self, key: &str) -> BoxFuture<Result<Screen, Failure>>;
}

/// The production [`TerminalControl`]: the PTY of any live run of this process.
#[must_use]
pub fn pty_control() -> Arc<dyn TerminalControl> {
    Arc::new(PtyControl)
}

struct PtyControl;

fn reach(key: &str) -> Result<Arc<Inner>, Failure> {
    lock(&LIVE)
        .get(key)
        .and_then(Weak::upgrade)
        .ok_or_else(|| Failure::new("pty_session_not_found", "No PTY runs under this key."))
}

impl TerminalControl for PtyControl {
    fn write(&self, key: &str, data: &str) -> BoxFuture<Result<(), Failure>> {
        let op = json!({ "op": "write", "sessionId": key, "data": data });
        let inner = reach(key);
        Box::pin(async move { inner?.request(op, None).await.map(|_| ()) })
    }

    fn resize(&self, key: &str, cols: u16, rows: u16) -> BoxFuture<Result<(), Failure>> {
        let op = json!({ "op": "resize", "sessionId": key, "cols": cols, "rows": rows });
        let inner = reach(key);
        Box::pin(async move { inner?.request(op, None).await.map(|_| ()) })
    }

    fn snapshot(&self, key: &str) -> BoxFuture<Result<Screen, Failure>> {
        let op = json!({ "op": "snapshot", "sessionId": key });
        let (inner, key) = (reach(key), key.to_owned());
        Box::pin(async move {
            let frame = inner?.request(op, Some(key)).await?;
            Ok(Screen {
                data: frame["snapshot"].as_str().unwrap_or_default().to_owned(),
                seq: frame["seq"].as_i64().unwrap_or_default(),
            })
        })
    }
}

/// [`ProcessPort`] over an in-process [`PtyHost`].
pub struct PtyPort {
    inner: Arc<Inner>,
}

struct Inner {
    host: Arc<PtyHost>,
    replies: Replies,
    delivered: Delivered,
    next: AtomicU64,
}

impl PtyPort {
    /// A host whose output and exits go to `events`.
    #[must_use]
    pub fn new(events: mpsc::Sender<PortEvent>) -> Self {
        let replies: Replies = Arc::default();
        let delivered: Delivered = Arc::default();
        let sink = LineSink {
            pending: Vec::new(),
            replies: Arc::clone(&replies),
            delivered: Arc::clone(&delivered),
            events,
        };
        let inner = Inner {
            host: Arc::new(PtyHost::new(Box::new(sink))),
            replies,
            delivered,
            next: AtomicU64::new(0),
        };
        Self {
            inner: Arc::new(inner),
        }
    }

    fn forget(&self, key: &str) {
        let mut live = lock(&LIVE);
        if live
            .get(key)
            .is_some_and(|w| w.ptr_eq(&Arc::downgrade(&self.inner)))
        {
            live.remove(key);
        }
        drop(live);
        lock(&self.inner.delivered).remove(key);
    }
}

impl Inner {
    /// One request line; every op the host knows answers before `handle_line` returns.
    fn request(
        &self,
        mut op: Value,
        snapshot_of: Option<String>,
    ) -> BoxFuture<Result<Value, Failure>> {
        let id = format!("r{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        lock(&self.replies).insert(id.clone(), Pending { tx, snapshot_of });
        op["id"] = json!(id);
        let (host, replies) = (Arc::clone(&self.host), Arc::clone(&self.replies));
        Box::pin(async move {
            let line = op.to_string();
            // A spawn is a blocking OS call: off the async workers.
            let handled = tokio::task::spawn_blocking(move || {
                let _ = host.handle_line(&line);
            })
            .await;
            // Whatever did not answer by now never will.
            lock(&replies).remove(&id);
            let (Ok(()), Ok(frame)) = (handled, rx.await) else {
                return Err(Failure::new(
                    "pty_request_failed",
                    "The PTY host did not answer.",
                ));
            };
            if frame.get("ok") == Some(&Value::Bool(true)) {
                return Ok(frame);
            }
            let code = frame["errorCode"].as_str().unwrap_or("pty_request_failed");
            let message = frame["message"]
                .as_str()
                .unwrap_or("The PTY request failed.");
            Err(Failure::new(code, message))
        })
    }
}

impl ProcessPort for PtyPort {
    fn spawn(&self, key: &str, spec: &SpawnSpec) -> BoxFuture<Result<u32, Failure>> {
        let mut spec = json!(spec);
        spec["contain"] = json!(true);
        // Reachable before the child can exit: an exit removes the key, so it never comes back.
        lock(&LIVE).insert(key.to_owned(), Arc::downgrade(&self.inner));
        let reply = self.inner.request(
            json!({ "op": "spawn", "sessionId": key, "spec": spec }),
            None,
        );
        let (weak, key) = (Arc::downgrade(&self.inner), key.to_owned());
        Box::pin(async move {
            let frame = match reply.await {
                Ok(frame) => frame,
                Err(failure) => {
                    let mut live = lock(&LIVE);
                    if live.get(&key).is_some_and(|w| w.ptr_eq(&weak)) {
                        live.remove(&key);
                    }
                    return Err(failure);
                }
            };
            frame["pid"]
                .as_u64()
                .and_then(|pid| u32::try_from(pid).ok())
                .ok_or_else(|| {
                    Failure::new(
                        "omp_process_identity_unknown",
                        "The native process could not be identified, so it is not supervised.",
                    )
                })
        })
    }

    fn kill(&self, key: &str) -> BoxFuture<()> {
        self.forget(key);
        let reply = self
            .inner
            .request(json!({ "op": "kill", "sessionId": key }), None);
        Box::pin(async move {
            let _ = reply.await;
        })
    }
}

impl Drop for PtyPort {
    fn drop(&mut self) {
        self.inner.host.dispose();
        let mine = Arc::downgrade(&self.inner);
        lock(&LIVE).retain(|_, port| !port.ptr_eq(&mine));
    }
}

/// The host's stdout: replies settle their request, data and exits go to the channel.
struct LineSink {
    pending: Vec<u8>,
    replies: Replies,
    delivered: Delivered,
    events: mpsc::Sender<PortEvent>,
}

impl LineSink {
    fn route(&self, line: &[u8]) {
        let Ok(frame) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        let key = frame["sessionId"].as_str().unwrap_or_default().to_owned();
        let event = match frame["type"].as_str() {
            Some("data") => PortEvent::Data {
                key,
                data: frame["data"].as_str().unwrap_or_default().to_owned(),
            },
            Some("exit") => PortEvent::Exit {
                key,
                code: frame["exitCode"]
                    .as_u64()
                    .and_then(|c| u32::try_from(c).ok())
                    .unwrap_or_default(),
            },
            _ => {
                if let Some(pending) = frame["id"]
                    .as_str()
                    .and_then(|id| lock(&self.replies).remove(id))
                {
                    let mut frame = frame;
                    // The host answers a snapshot after every output frame the screen holds:
                    // the count handed on so far is the seq of the newest of them.
                    if let Some(key) = &pending.snapshot_of {
                        frame["seq"] = json!(lock(&self.delivered).get(key).copied().unwrap_or(0));
                    }
                    let _ = pending.tx.send(frame);
                }
                return;
            }
        };
        let (data_of, exited) = match &event {
            PortEvent::Data { key, .. } => (Some(key.clone()), None),
            PortEvent::Exit { key, .. } => (None, Some(key.clone())),
        };
        // Output and exits are written by the host's own threads, never on an async worker, so
        // waiting for room here bounds what is held without dropping an exit. A closed channel
        // means the folder is gone.
        let sent = if tokio::runtime::Handle::try_current().is_ok() {
            self.events.try_send(event).is_ok()
        } else {
            self.events.blocking_send(event).is_ok()
        };
        if let (true, Some(key)) = (sent, data_of) {
            *lock(&self.delivered).entry(key).or_default() += 1;
        }
        if let Some(key) = exited {
            lock(&self.delivered).remove(&key);
            lock(&LIVE).remove(&key);
        }
    }
}

impl Write for LineSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.pending.extend_from_slice(bytes);
        while let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            self.route(&line[..end]);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use base64::Engine as _;

    use super::*;

    fn shell_spec() -> SpawnSpec {
        let (file, args) = if cfg!(windows) {
            (
                std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()),
                vec!["/d".to_owned()],
            )
        } else {
            ("/bin/sh".to_owned(), vec!["-i".to_owned()])
        };
        SpawnSpec {
            file,
            args,
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            env: std::env::vars().collect(),
            cols: 80,
            rows: 24,
            term: "xterm-256color".to_owned(),
        }
    }

    fn decode(data: &str) -> String {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// TC-PTY-CTL-01: a viewer reaches a live run's PTY by its key: its keystrokes reach the
    /// child, a resize is accepted, the screen comes with the seq of the last frame it shows;
    /// a killed PTY is out of reach.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_viewer_writes_resizes_and_reads_a_live_pty() {
        let (tx, mut rx) = mpsc::channel(EVENT_BUFFER);
        let port = PtyPort::new(tx);
        let key = format!("{}:1", crate::discovery::random_uuid().expect("uuid"));
        port.spawn(&key, &shell_spec()).await.expect("spawn");
        let control = pty_control();
        control
            .write(&key, "echo viewer-round-trip\r")
            .await
            .expect("write");
        let (mut frames, mut output) = (0_i64, String::new());
        while output.matches("viewer-round-trip").count() < 2 {
            let event = tokio::time::timeout(Duration::from_secs(20), rx.recv())
                .await
                .expect("output in time")
                .expect("open");
            if let PortEvent::Data { key: k, data } = event {
                assert_eq!(k, key);
                frames += 1;
                output.push_str(&decode(&data));
            }
        }
        control.resize(&key, 100, 30).await.expect("resize");
        let screen = control.snapshot(&key).await.expect("snapshot");
        assert!(
            decode(&screen.data).contains("viewer-round-trip"),
            "{screen:?}"
        );
        // Every frame received before the snapshot is on the screen: its seq is not older.
        assert!(
            screen.seq >= frames && frames > 0,
            "{} < {frames}",
            screen.seq
        );
        port.kill(&key).await;
        let gone = control.write(&key, "x").await.expect_err("killed");
        assert_eq!(gone.code, "pty_session_not_found");
    }
}
