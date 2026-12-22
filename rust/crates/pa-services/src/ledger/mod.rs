//! The Cây git ledger (`server/src/ledger/ledgerService.ts`), served to Node as
//! the `ledger` service. Every member is an rpc; `watched()` stays in the Node
//! stub (design §5.8.2), which also tells Rust how many snapshot listeners it
//! has (`ledger.watch [count]`) and re-sends it after a reconnect. Snapshots go
//! out as `ledger.snapshot`, log lines as `ledger.log`, and Node answers the
//! reverse calls `ledger.extraRepoPaths []` and `ledger.workspaceFor [path]`.
//! The project tree keeps its own Node reader of activity.db (§5.8.10).

mod commands;
pub(crate) mod constants;
mod coordination;
pub(crate) mod db;
pub(crate) mod git;
mod merge_blocks;
mod overlap;
pub(crate) mod process;
mod service;
mod spam;
pub(crate) mod text;
mod timeline;
mod tool_usage;
mod view;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pa_rpc::{BoxFuture, Hub, RpcError, Service};
use serde::Serialize;
use serde_json::Value;

use self::constants::{
    DB_SEGMENTS, OVERLAP_SCRIPT_SEGMENTS, POLL_INTERVAL_MS, TOOL_USAGE_FILE_SEGMENTS,
    TOOL_USAGE_SCRIPT_SEGMENTS, WHO_SCRIPT_SEGMENTS,
};
use self::service::{Inner, LedgerConfig};

/// The service name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "ledger";

/// Where the ledger reads and what it runs; production uses the defaults.
#[derive(Debug, Clone, Default)]
pub struct LedgerSettings {
    /// The git program and its leading arguments; `git` on PATH, as Node runs it, when empty.
    pub git: Vec<String>,
    /// The python program and its leading arguments; `python` on PATH, as Node runs it, when empty.
    pub python: Vec<String>,
    /// The home folder holding `.omp`; the user's home when unset.
    pub home: Option<PathBuf>,
    /// The poll interval; 10 s when unset.
    pub poll_interval: Option<Duration>,
}

/// The `ledger` service.
pub struct Ledger {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Ledger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ledger").finish_non_exhaustive()
    }
}

fn under(home: &std::path::Path, segments: &[&str]) -> PathBuf {
    segments
        .iter()
        .fold(home.to_path_buf(), |path, segment| path.join(segment))
}

fn program(configured: &[String], default: &str) -> Vec<String> {
    if configured.is_empty() {
        vec![default.to_owned()]
    } else {
        configured.to_vec()
    }
}

impl Ledger {
    /// An idle ledger: it polls only while Node listens or asks.
    #[must_use]
    pub fn new(hub: Hub, settings: &LedgerSettings) -> Self {
        let home = settings
            .home
            .clone()
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        let poll_ms = u64::try_from(POLL_INTERVAL_MS).unwrap_or(10_000);
        let config = LedgerConfig {
            db: under(&home, &DB_SEGMENTS),
            git: git::Git {
                program: program(&settings.git, "git"),
            },
            python: program(&settings.python, "python"),
            who_script: under(&home, &WHO_SCRIPT_SEGMENTS),
            overlap_script: under(&home, &OVERLAP_SCRIPT_SEGMENTS),
            tool_usage_script: under(&home, &TOOL_USAGE_SCRIPT_SEGMENTS),
            tool_usage_file: under(&home, &TOOL_USAGE_FILE_SEGMENTS),
            poll: settings
                .poll_interval
                .unwrap_or(Duration::from_millis(poll_ms)),
        };
        Self {
            inner: Inner::new(hub, config),
        }
    }

    /// The ledger's state, for the slices that require it (work items' conflict check, §12b.3).
    pub(crate) fn inner(&self) -> &Arc<Inner> {
        &self.inner
    }
}

/// What the projects engine reads and asks of the ledger in process (task 3.6).
impl Ledger {
    /// The tree's own read-only reader of the activity database and the ledger's git runner
    /// (`LedgerTreeReader`).
    pub(crate) fn tree_reader(&self) -> (db::Source, git::Git) {
        let config = self.inner.config();
        (db::Source::new(config.db.clone()), config.git.clone())
    }

    /// `ledger.getView` with its open sessions only (what the fleet reads of it).
    pub(crate) async fn open_view(&self) -> Option<Value> {
        let view = view::with_open_sessions(self.inner.get_view().await);
        serde_json::to_value(view).ok()
    }

    /// `ledger.repoScan`: one repo's scan from the shared cache.
    pub(crate) async fn repo_scan(&self, repo: &str) -> git::RepoScan {
        self.inner.repo_scan(repo).await
    }

    /// `ledger.currentOverlapScans`: the overlap scans read so far, without waiting for one.
    pub(crate) async fn current_overlap_scans(
        &self,
    ) -> Vec<pa_protocol::messages::LedgerOverlapScan> {
        self.inner.overlap_scans(false).await
    }

    /// `ledger.sendMessage`: `Err` carries the refusal's reason, when it gave one.
    pub(crate) async fn send_message(
        &self,
        session_id: &str,
        text: &str,
    ) -> Result<(), Option<String>> {
        let outcome = self.inner.send_message(session_id, text).await;
        if outcome.ok {
            Ok(())
        } else {
            Err(outcome.reason)
        }
    }
}

fn invalid() -> RpcError {
    RpcError::InvalidParams("Tham số không hợp lệ.".to_owned())
}

fn text_arg(params: &Value, index: usize) -> Result<String, RpcError> {
    params
        .get(index)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(invalid)
}

fn reply<T: Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|error| RpcError::service("Error", None, error.to_string()))
}

/// Runs `work` as the reply future.
fn answer<F>(work: F) -> BoxFuture<Result<Value, RpcError>>
where
    F: std::future::Future<Output = Result<Value, RpcError>> + Send + 'static,
{
    Box::pin(work)
}

impl Service for Ledger {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let inner = Arc::clone(&self.inner);
        match method {
            "getView" => answer(async move { reply(&inner.get_view().await) }),
            "overlapScans" => answer(async move { reply(&inner.overlap_scans(true).await) }),
            "currentOverlapScans" => {
                answer(async move { reply(&inner.overlap_scans(false).await) })
            }
            "repoScan" => answer(async move {
                let repo = text_arg(&params, 0)?;
                reply(&inner.repo_scan(&repo).await)
            }),
            "timeline" => answer(async move {
                let window = params
                    .get(0)
                    .and_then(Value::as_i64)
                    .filter(|w| *w > 0)
                    .ok_or_else(invalid)?;
                reply(&inner.timeline(window).await)
            }),
            "fileDiff" => answer(async move {
                let (worktree, path) = (text_arg(&params, 0)?, text_arg(&params, 1)?);
                reply(&inner.file_diff(&worktree, &path).await)
            }),
            "fileHistory" => {
                answer(async move { Ok(inner.file_history(&text_arg(&params, 0)?).await) })
            }
            "coordination" => {
                answer(async move { Ok(inner.coordination(&text_arg(&params, 0)?).await) })
            }
            "toolUsage" => answer(async move {
                let refresh = params.get(1).and_then(Value::as_bool).unwrap_or(false);
                Ok(inner.tool_usage(&text_arg(&params, 0)?, refresh).await)
            }),
            "sendMessage" => answer(async move {
                let (session, text) = (text_arg(&params, 0)?, text_arg(&params, 1)?);
                reply(&inner.send_message(&session, &text).await)
            }),
            // State changes run here, in frame order; the replies need no wait.
            "rescope" => {
                inner.rescope();
                answer(async { Ok(Value::Null) })
            }
            "watch" => {
                let count = params.get(0).and_then(Value::as_u64).map(usize::try_from);
                match count {
                    Some(Ok(count)) => {
                        inner.watch(count);
                        answer(async { Ok(Value::Null) })
                    }
                    _ => answer(async { Err(invalid()) }),
                }
            }
            other => {
                let missing = RpcError::MethodNotFound(other.to_owned());
                answer(async move { Err(missing) })
            }
        }
    }
}
