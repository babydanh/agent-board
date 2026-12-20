//! One folder's session logs (`SessionLog`), written by one thread that owns the writer: the
//! held assistant text survives between deltas, every entry of a folder goes through one queue in
//! the order it was given (lossless), and the disk writes stay off the async workers.
//!
//! The queue holds at most [`LOG_QUEUE`] commands: a sender finding it full waits until the
//! writer drains one (backpressure, nothing dropped), so a flood of deltas cannot grow memory.
//!
//! Scope: one per open folder, stopped when the folder is dropped (held text is flushed first).

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::oneshot;

use pa_domain::company::session_log::{
    SessionLog, SessionLogContext, SessionLogInput, SessionLogOptions,
};
use serde_json::Value;

use crate::company::os_fs::OsFs;

/// Where a written entry goes: the session id and the entry as JSON.
pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// Commands one folder's log queue holds before a sender waits for the writer.
pub const LOG_QUEUE: usize = 4096;

type Done = Option<oneshot::Sender<()>>;

enum Command {
    Record(String, SessionLogInput, Done),
    Text(String, SessionLogContext, String),
    Flush(String, Done),
}

/// The writer thread of one folder's logs.
pub struct LogActor {
    tx: Mutex<Option<mpsc::SyncSender<Command>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl LogActor {
    /// Starts the writer of `directory`; each written entry goes to `emit`.
    #[must_use]
    pub fn start(directory: PathBuf, now: fn() -> String, emit: Emit) -> Self {
        Self::with_capacity(directory, now, emit, LOG_QUEUE)
    }

    /// [`LogActor::start`] with a queue of `capacity` commands.
    #[must_use]
    pub fn with_capacity(
        directory: PathBuf,
        now: fn() -> String,
        emit: Emit,
        capacity: usize,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Command>(capacity);
        let thread = std::thread::spawn(move || {
            let sink = Arc::clone(&emit);
            let mut log = SessionLog::new(
                OsFs,
                SessionLogOptions {
                    directory,
                    now: Box::new(now),
                    on_entry: Box::new(move |id, entry| {
                        sink(id, serde_json::to_value(entry).unwrap_or(Value::Null));
                    }),
                    on_write_error: Box::new(|id, error| {
                        eprintln!("[Pixel Agents] session log of {id} not written: {error}");
                    }),
                },
            );
            for command in rx {
                let (id, result, done) = match command {
                    Command::Record(id, input, done) => {
                        let result = log.record(&id, input);
                        (id, result, done)
                    }
                    Command::Text(id, context, chunk) => {
                        let result = log.text(&id, &context, &chunk);
                        (id, result, None)
                    }
                    Command::Flush(id, done) => {
                        let result = log.flush(&id);
                        (id, result, done)
                    }
                };
                if let Err(error) = result {
                    eprintln!("[Pixel Agents] session log of {id}: {}", error.message);
                }
                if let Some(done) = done {
                    let _ = done.send(());
                }
            }
            let _ = log.flush_all();
        });
        Self {
            tx: Mutex::new(Some(tx)),
            thread: Mutex::new(Some(thread)),
        }
    }

    fn send(&self, command: Command) {
        // The sender is cloned out so a full queue holds this caller only, not the lock.
        let tx = self
            .tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(tx) = tx else { return };
        if let Err(mpsc::TrySendError::Full(command)) = tx.try_send(command) {
            // Full: wait for the writer (it never waits on anything but the disk). On a runtime
            // worker the wait hands the worker's other tasks on first, so a run that floods its
            // log slows itself, not the server.
            let wait = move || {
                let _ = tx.send(command);
            };
            let flavor = tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor());
            if matches!(flavor, Ok(tokio::runtime::RuntimeFlavor::MultiThread)) {
                tokio::task::block_in_place(wait);
            } else {
                wait();
            }
        }
    }

    /// Records one entry and resolves once it is written (and emitted).
    pub async fn record_written(&self, session_id: &str, input: SessionLogInput) {
        let (done, written) = oneshot::channel();
        self.send(Command::Record(session_id.to_owned(), input, Some(done)));
        let _ = written.await;
    }

    /// Records one entry after everything queued before it.
    pub fn record(&self, session_id: &str, input: SessionLogInput) {
        self.send(Command::Record(session_id.to_owned(), input, None));
    }

    /// Adds assistant text to the session's held run.
    pub fn text(&self, session_id: &str, context: SessionLogContext, chunk: &str) {
        self.send(Command::Text(
            session_id.to_owned(),
            context,
            chunk.to_owned(),
        ));
    }

    /// Writes the session's held text.
    pub fn flush(&self, session_id: &str) {
        self.send(Command::Flush(session_id.to_owned(), None));
    }

    /// Writes the session's held text after everything queued before it; resolves once written,
    /// so a session's log can be erased right after with nothing left to recreate it.
    pub async fn flush_written(&self, session_id: &str) {
        let (done, written) = oneshot::channel();
        self.send(Command::Flush(session_id.to_owned(), Some(done)));
        let _ = written.await;
    }
}

impl Drop for LogActor {
    fn drop(&mut self) {
        // Closing the queue ends the thread once it has written what was queued.
        self.tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}
#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use pa_domain::company::session_log::SessionLogInput;
    use pa_protocol::messages::CompanySessionLogEntryKind;
    use serde_json::Value;

    use super::{Emit, LogActor};

    const SESSION: &str = "00000000-0000-4000-8000-000000000001";

    // TC-LOG-BOUND-01: a full queue holds the sender until the writer drains it; every entry
    // is still written, in order.
    #[test]
    fn a_full_queue_holds_the_sender_and_loses_nothing() {
        let dir = std::env::temp_dir().join(format!("pa-log-bound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let written = Arc::clone(&seen);
        let emit: Emit = Arc::new(move |_id, entry| {
            // Bounded, so a failed assertion cannot leave the writer (and the drop) waiting.
            let _ = gate
                .lock()
                .expect("gate")
                .recv_timeout(Duration::from_secs(5));
            written.lock().expect("seen").push(entry["text"].clone());
        });
        let now = || "2026-12-20T00:00:00.000Z".to_owned();
        let actor = Arc::new(LogActor::with_capacity(dir.clone(), now, emit, 2));
        let finished = Arc::new(AtomicBool::new(false));
        let (sender, done) = (Arc::clone(&actor), Arc::clone(&finished));
        let thread = std::thread::spawn(move || {
            for i in 0..10 {
                let input =
                    SessionLogInput::new(CompanySessionLogEntryKind::State, 1, &format!("e{i}"));
                sender.record(SESSION, input);
            }
            done.store(true, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            !finished.load(Ordering::SeqCst),
            "the sender waits on a full queue"
        );
        for _ in 0..10 {
            open.send(()).expect("open");
        }
        thread.join().expect("sender");
        drop(actor);
        let texts: Vec<Value> = (0..10).map(|i| Value::from(format!("e{i}"))).collect();
        assert_eq!(*seen.lock().expect("seen"), texts);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
