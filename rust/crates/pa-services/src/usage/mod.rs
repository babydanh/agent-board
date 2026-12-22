//! Usage reader: the limits, history, stats and Claude Code usage reads behind
//! the board's usage page (port of `server/src/company/usagePage.ts` and what
//! it uses; Node keeps only the dispatcher).
//!
//! The OMP command is a reverse RPC into Node on every read, exactly where
//! Node calls its `command()` (`usage.command` returns `{file, args, cwd}`;
//! `resolveNativeLaunch` stays in Node until 3.2). Replies are the objects
//! Node's `UsageControl` resolves, failures are `CompanyError` with Node's
//! codes. The conformance suite `server/__tests__/conformance/usage.test.ts`
//! runs both implementations through the same cases.

mod cache;
mod claude;
mod clock;
mod error;
mod fields;
mod params;
mod payload;
mod quota;
mod reader;
mod redact;
pub(crate) mod runner;
mod stats;

/// RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token of this service.
pub const NAME: &str = "usage";

use std::sync::Arc;

use pa_rpc::{BoxFuture, Hub, RpcError, Service};
use serde_json::Value;

use params::{claude_params, history_params, limits_params, stats_params};
use reader::Reader;

/// The usage service. Reads are cached per slot, so it is cheap to ask again.
pub struct Usage {
    reader: Arc<Reader>,
}

impl Usage {
    /// A service that asks Node for the OMP command through `hub` on every read.
    #[must_use]
    pub fn new(hub: Hub) -> Self {
        Self {
            reader: Arc::new(Reader::new(hub)),
        }
    }
}

impl Service for Usage {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let reader = Arc::clone(&self.reader);
        match method {
            "limits" => Box::pin(async move {
                let force = limits_params(&params)?;
                Ok(reader.limits(force).await?)
            }),
            "history" => Box::pin(async move {
                let (days, force) = history_params(&params)?;
                Ok(reader.history(days, force).await?)
            }),
            "stats" => Box::pin(async move {
                let (range, force) = stats_params(&params)?;
                Ok(reader.stats(range, force).await?)
            }),
            "claude" => Box::pin(async move {
                let (days, force) = claude_params(&params)?;
                Ok(reader.claude(days, force).await?)
            }),
            other => {
                let missing = RpcError::MethodNotFound(other.to_owned());
                Box::pin(async move { Err(missing) })
            }
        }
    }
}

/// A scratch folder for tests, removed on drop.
#[cfg(test)]
mod testing {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    pub(super) struct TempDir(PathBuf);

    impl TempDir {
        pub(super) fn new() -> Self {
            let name = format!(
                "pa-usage-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            );
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).expect("create the test folder");
            Self(path)
        }

        pub(super) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
