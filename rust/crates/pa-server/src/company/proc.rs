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
//! run start and dropped with the folder, which kills every PTY it still holds.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::io::Write;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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

type Replies = Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>;

/// [`ProcessPort`] over an in-process [`PtyHost`].
pub struct PtyPort {
    host: Arc<PtyHost>,
    replies: Replies,
    next: AtomicU64,
}

impl PtyPort {
    /// A host whose output and exits go to `events`.
    #[must_use]
    pub fn new(events: mpsc::Sender<PortEvent>) -> Self {
        let replies: Replies = Arc::default();
        let sink = LineSink {
            pending: Vec::new(),
            replies: Arc::clone(&replies),
            events,
        };
        Self {
            host: Arc::new(PtyHost::new(Box::new(sink))),
            replies,
            next: AtomicU64::new(0),
        }
    }

    /// One request line; every op the host knows answers before `handle_line` returns.
    fn request(&self, mut op: Value) -> BoxFuture<Result<Value, Failure>> {
        let id = format!("r{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        lock(&self.replies).insert(id.clone(), tx);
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
        let reply = self.request(json!({ "op": "spawn", "sessionId": key, "spec": spec }));
        Box::pin(async move {
            let frame = reply.await?;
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
        let reply = self.request(json!({ "op": "kill", "sessionId": key }));
        Box::pin(async move {
            let _ = reply.await;
        })
    }
}

impl Drop for PtyPort {
    fn drop(&mut self) {
        self.host.dispose();
    }
}

/// The host's stdout: replies settle their request, data and exits go to the channel.
struct LineSink {
    pending: Vec<u8>,
    replies: Replies,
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
                if let Some(tx) = frame["id"]
                    .as_str()
                    .and_then(|id| lock(&self.replies).remove(id))
                {
                    let _ = tx.send(frame);
                }
                return;
            }
        };
        // Output and exits are written by the host's own threads, never on an async worker, so
        // waiting for room here bounds what is held without dropping an exit. A closed channel
        // means the folder is gone.
        if tokio::runtime::Handle::try_current().is_ok() {
            let _ = self.events.try_send(event);
        } else {
            let _ = self.events.blocking_send(event);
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
