//! The MCP servers of the user's Claude config, replicated to Node (design 12b.4.3).
//!
//! The file (`~/.claude.json`) can hold credentials, so only `pa-domain`'s sanitized copy goes over
//! the pipe, as text so the key order Node reads is the file's. Rust re-reads the file when its size
//! or modification time changes, polled once a second while a Node is attached; the first read is
//! done before the first snapshot is answered.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use pa_domain::company::claude::mcp::sanitize_config;
use pa_rpc::{Hub, Replica};
use serde_json::{Value, json};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `(size, modified)` of the config file, the same stamp Node compares.
type Stamp = (u64, Option<SystemTime>);

/// The replicated `mcpConfig` and the watch that keeps it current.
pub(super) struct McpReplica {
    hub: Hub,
    path: Option<PathBuf>,
    poll: Duration,
    replica: Replica,
    seen: Mutex<Option<Stamp>>,
    published: Mutex<Option<String>>,
    watching: AtomicBool,
}

impl McpReplica {
    pub(super) fn new(hub: Hub, path: Option<PathBuf>, poll: Duration) -> Arc<Self> {
        let replica = Replica::new(&hub, super::NAME, state(None));
        Arc::new(Self {
            hub,
            path,
            poll,
            replica,
            seen: Mutex::new(None),
            published: Mutex::new(None),
            watching: AtomicBool::new(false),
        })
    }

    /// The `$replica` answer: reads the file first, and starts the watch if none runs.
    pub(super) fn snapshot(self: &Arc<Self>) -> Value {
        self.scan();
        if !self.watching.swap(true, Ordering::SeqCst) {
            let watch = Arc::clone(self);
            tokio::spawn(async move { watch.run().await });
        }
        self.replica.snapshot()
    }

    /// The sanitized config as it is on disk now (read again when its stamp changed).
    pub(super) fn current(&self) -> Option<String> {
        self.scan();
        lock(&self.published).clone()
    }

    async fn run(self: Arc<Self>) {
        // Ends with the Node it serves; the next `$replica` starts it again.
        while self.hub.generation().is_some() {
            tokio::time::sleep(self.poll).await;
            self.scan();
        }
        self.watching.store(false, Ordering::SeqCst);
    }

    /// Re-reads the file when its stamp changed and publishes the new copy.
    fn scan(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let stamp = std::fs::metadata(path)
            .ok()
            .map(|meta| (meta.len(), meta.modified().ok()));
        {
            let mut seen = lock(&self.seen);
            if *seen == stamp && stamp.is_some() {
                return;
            }
            *seen = stamp;
        }
        let copy = stamp
            .and_then(|_| std::fs::read_to_string(path).ok())
            .and_then(|text| sanitize_config(&text));
        let mut published = lock(&self.published);
        if *published == copy {
            return;
        }
        self.replica.publish(state(copy.as_deref()));
        *published = copy;
    }
}

fn state(copy: Option<&str>) -> Value {
    json!({ "mcpConfig": copy })
}
