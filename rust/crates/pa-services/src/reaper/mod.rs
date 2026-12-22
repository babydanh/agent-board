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
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use tracker::{Ended, Tracker};

/// `BROWSER_REAPER_CHECK_INTERVAL_MS`.
const CHECK_INTERVAL: Duration = Duration::from_secs(120);

/// The reaper service; it lives as long as the host and serves each Node in turn.
pub struct Reaper {
    inner: Arc<Inner>,
}

struct Inner {
    tracker: Tracker,
    interval: Duration,
    timer: Mutex<Option<Ticker>>,
}

/// The running periodic check. Switching off asks it to stop between checks, never
/// mid-check: aborting would kill an `omp ps stop` whose attempt is already counted.
struct Ticker {
    stop: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Reaper {
    /// A reaper that asks Node for the OMP command and publishes through `hub`;
    /// on Windows it reads process memory with `powershell`.
    #[must_use]
    pub fn new(hub: Hub, powershell: PathBuf) -> Self {
        let replica = Replica::new(&hub, NAME, json!({ "status": Tracker::initial_status() }));
        Self::with_tracker(Tracker::new(hub, replica, powershell), CHECK_INTERVAL)
    }

    /// A reaper over `tracker` that checks every `interval`.
    fn with_tracker(tracker: Tracker, interval: Duration) -> Self {
        Self {
            inner: Arc::new(Inner {
                tracker,
                interval,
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
            if let Some(ticker) = timer.take() {
                ticker.stop.notify_one();
            }
            return;
        }
        if timer
            .as_ref()
            .is_some_and(|ticker| !ticker.task.is_finished())
        {
            return;
        }
        let stop = Arc::new(Notify::new());
        let inner = Arc::clone(self);
        let signal = Arc::clone(&stop);
        let task = tokio::spawn(async move { inner.tick(&signal).await });
        *timer = Some(Ticker { stop, task });
    }

    /// Checks every interval (the first after one interval, like `setInterval`)
    /// until a check finds no Node attached or `stop` is signalled; a check in
    /// progress always runs to its end.
    async fn tick(&self, stop: &Notify) {
        let start = tokio::time::Instant::now() + self.interval;
        let mut interval = tokio::time::interval_at(start, self.interval);
        loop {
            tokio::select! {
                biased;
                () = stop.notified() => return,
                _ = interval.tick() => {}
            }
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
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::usage::runner::{OmpCommand, RunResult};
    use probes::{Pending, Probes};
    use tracker::Clock;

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
    /// A machine whose `omp ps stop` waits for the test, then records that it ran to its end.
    #[derive(Default)]
    struct SlowStop {
        entered: tokio::sync::Notify,
        release: tokio::sync::Notify,
        finished: std::sync::atomic::AtomicBool,
    }

    fn daemon() -> Value {
        json!({
            "name": "omp.browser.headless", "state": "ready", "persist": false, "detached": false,
            "id": "browser-1", "pid": 4_000_004, "startedAt": 0,
            "readyMatch": "DevTools listening on ws://127.0.0.1:9222/devtools/browser/x",
        })
    }

    impl Probes for SlowStop {
        fn command(&self) -> Pending<'_, Result<Value, RpcError>> {
            Box::pin(async { Ok(json!({ "file": "omp", "args": [], "cwd": "/w" })) })
        }

        fn omp<'a>(
            &'a self,
            _command: &'a OmpCommand,
            argv: &'a [String],
            _cwd: Option<&'a str>,
        ) -> Pending<'a, RunResult> {
            Box::pin(async move {
                let stdout = match argv.get(1).map(String::as_str) {
                    Some("--all") => {
                        json!([{ "kind": "project", "projectDir": "/w", "daemons": [daemon()] }])
                            .to_string()
                    }
                    Some("info") => daemon().to_string(),
                    _ => {
                        self.entered.notify_one();
                        self.release.notified().await;
                        self.finished.store(true, Ordering::SeqCst);
                        String::new()
                    }
                };
                RunResult {
                    stdout,
                    stderr: String::new(),
                    exit_code: Some(0),
                    timed_out: false,
                }
            })
        }

        fn page_list(&self, _port: u16) -> Pending<'_, Result<Value, String>> {
            Box::pin(async { Ok(json!([])) })
        }

        fn tree_memory<'a>(&'a self, _pid: i64, _cwd: &'a str) -> Pending<'a, f64> {
            Box::pin(async { 0.0 })
        }
    }

    #[tokio::test]
    async fn switching_off_should_let_a_running_stop_finish() {
        let hub = Hub::default();
        let replica = Replica::new(&hub, NAME, json!({}));
        let machine = Arc::new(SlowStop::default());
        let now = Arc::new(std::sync::atomic::AtomicI64::new(0));
        let clock: Clock = {
            let now = Arc::clone(&now);
            Arc::new(move || now.load(Ordering::SeqCst))
        };
        let probes: Arc<dyn Probes> = machine.clone();
        let tracker = Tracker::with_probes(hub, replica, probes, clock);
        let reaper = Reaper::with_tracker(tracker, Duration::from_millis(10));
        reaper.inner.tracker.set_enabled(true);
        reaper.inner.tracker.check(false).await;
        now.store(i64::MAX / 2, Ordering::SeqCst);
        reaper.inner.start(true);
        tokio::time::timeout(Duration::from_secs(5), machine.entered.notified())
            .await
            .expect("the periodic check reaches the stop");
        reaper.inner.start(false);
        machine.release.notify_one();
        for _ in 0..100 {
            if machine.finished.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(machine.finished.load(Ordering::SeqCst));
    }
}
