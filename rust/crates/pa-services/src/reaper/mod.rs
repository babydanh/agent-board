//! Browser reaper: stops omp's idle headless browsers (port of
//! `server/src/company/browserReaper.ts` and its probes; task 2.8b).
//!
//! Each check reads `omp ps --all --json`, counts the page targets on every
//! ready browser's loopback `DevTools` endpoint, and stops a browser only after
//! it has held zero pages for the grace period ("Dọn ngay" skips the grace).
//! Right before each stop the daemon is re-read (`omp ps info`). Checks run one
//! at a time.
//!
//! Node's side (`rustBrowserReaper` in `server/src/rust/services.ts`): the
//! status is a replica (`{status}`) whose browsers carry `startedAtMs`, so the
//! stub computes `uptimeMs` on read (§5.8.3); each status change is also sent as
//! `reaper.status`, and each log line as `reaper.log` for Node's board log. The OMP
//! command is the reverse call `reaper.resolveCommand`
//! on every check (§5.8.7: a failure skips that check). `stop` never reaches
//! Rust: it detaches Node's connection (§5.8.1). The periodic check ends at the
//! first tick that finds no Node to ask and starts again with the next `start`, which
//! Node also re-sends after its client reconnects.

mod parse;
mod probes;
mod tracker;

/// RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token of this service.
pub const NAME: &str = "reaper";

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pa_rpc::{BoxFuture, Hub, REPLICA_METHOD, Replica, RpcError, Service};
use serde_json::{Value, json};
use tokio::task::AbortHandle;

use tracker::{Ended, Tracker};

/// `BROWSER_REAPER_CHECK_INTERVAL_MS`.
const CHECK_INTERVAL: Duration = Duration::from_secs(120);

/// The reaper service; it lives as long as the host and serves each Node in turn.
pub struct Reaper {
    inner: Arc<Inner>,
}

struct Inner {
    tracker: Tracker,
    timer: Mutex<Option<AbortHandle>>,
}

impl Reaper {
    /// A reaper that asks Node for the OMP command and publishes through `hub`;
    /// on Windows it reads process memory with `powershell`.
    #[must_use]
    pub fn new(hub: Hub, powershell: PathBuf) -> Self {
        let replica = Replica::new(&hub, NAME, json!({ "status": Tracker::initial_status() }));
        Self {
            inner: Arc::new(Inner {
                tracker: Tracker::new(hub, replica, powershell),
                timer: Mutex::new(None),
            }),
        }
    }
}

impl Inner {
    /// Publishes the status and, when on, starts the periodic check unless it runs.
    fn start(self: &Arc<Self>, enabled: bool) {
        self.tracker.set_enabled(enabled);
        let mut timer = self.timer.lock().unwrap_or_else(PoisonError::into_inner);
        if !enabled {
            if let Some(handle) = timer.take() {
                handle.abort();
            }
            return;
        }
        if timer.as_ref().is_some_and(|handle| !handle.is_finished()) {
            return;
        }
        let inner = Arc::clone(self);
        *timer = Some(tokio::spawn(async move { inner.tick().await }).abort_handle());
    }

    /// Checks every interval (the first after one interval, like `setInterval`)
    /// until a check finds no Node attached.
    async fn tick(&self) {
        let start = tokio::time::Instant::now() + CHECK_INTERVAL;
        let mut interval = tokio::time::interval_at(start, CHECK_INTERVAL);
        loop {
            interval.tick().await;
            if self.tracker.check(false).await == Ended::Detached {
                return;
            }
        }
    }
}

impl Service for Reaper {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let inner = Arc::clone(&self.inner);
        match method {
            REPLICA_METHOD => {
                let snapshot = inner.tracker.replica_snapshot();
                Box::pin(async move { Ok(snapshot) })
            }
            "start" => Box::pin(async move {
                let enabled = params
                    .get(0)
                    .and_then(Value::as_bool)
                    .ok_or_else(|| RpcError::InvalidParams("start takes [enabled]".to_owned()))?;
                inner.start(enabled);
                Ok(Value::Null)
            }),
            "check" => Box::pin(async move {
                inner.tracker.check(false).await;
                Ok(Value::Null)
            }),
            "reapNow" => Box::pin(async move {
                inner.tracker.check(true).await;
                Ok(Value::Null)
            }),
            other => {
                let missing = RpcError::MethodNotFound(other.to_owned());
                Box::pin(async move { Err(missing) })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_check_without_node_should_end_as_detached() {
        let reaper = Reaper::new(Hub::default(), PathBuf::from("powershell.exe"));
        reaper.inner.tracker.set_enabled(true);
        assert_eq!(reaper.inner.tracker.check(false).await, Ended::Detached);
    }

    #[tokio::test]
    async fn start_should_publish_the_status_with_its_switch() {
        let reaper = Reaper::new(Hub::default(), PathBuf::from("powershell.exe"));
        reaper.inner.start(false);
        let snapshot = reaper.inner.tracker.replica_snapshot();
        assert_eq!(snapshot["state"]["status"]["enabled"], false);
    }
}
