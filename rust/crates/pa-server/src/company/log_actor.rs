//! One folder's session logs (`SessionLog`), written by one thread that owns the writer: the
//! held assistant text survives between deltas, every entry of a folder goes through one queue in
//! the order it was given (lossless), and the disk writes stay off the async workers.
//!
//! Scope: one per open folder, stopped when the folder is dropped (held text is flushed first).

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use pa_domain::company::session_log::{
    SessionLog, SessionLogContext, SessionLogInput, SessionLogOptions,
};
use serde_json::Value;

use crate::company::os_fs::OsFs;

/// Where a written entry goes: the session id and the entry as JSON.
pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

enum Command {
    Record(String, SessionLogInput, Option<mpsc::Sender<()>>),
    Text(String, SessionLogContext, String),
    Flush(String, Option<mpsc::Sender<()>>),
}

/// The writer thread of one folder's logs.
pub struct LogActor {
    tx: Mutex<Option<mpsc::Sender<Command>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl LogActor {
    /// Starts the writer of `directory`; each written entry goes to `emit`.
    #[must_use]
    pub fn start(directory: PathBuf, now: fn() -> String, emit: Emit) -> Self {
        let (tx, rx) = mpsc::channel::<Command>();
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
        let tx = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tx) = tx.as_ref() {
            let _ = tx.send(command);
        }
    }

    /// Records one entry and returns once it is written (and emitted).
    pub fn record_sync(&self, session_id: &str, input: SessionLogInput) {
        let (done, written) = mpsc::channel();
        self.send(Command::Record(session_id.to_owned(), input, Some(done)));
        let _ = written.recv();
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
        let (done, written) = mpsc::channel();
        self.send(Command::Flush(session_id.to_owned(), Some(done)));
        let _ = tokio::task::spawn_blocking(move || written.recv()).await;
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
