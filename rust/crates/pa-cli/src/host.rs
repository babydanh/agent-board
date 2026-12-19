//! Opens the RPC endpoint and supervises the Node board until it exits for good.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

use std::sync::Arc;

use pa_rpc::{Endpoint, Registry, RpcServer, Secret, ServeOptions};
use pa_services::slices::CLOSE_WAIT;

use crate::args::HostArgs;
use crate::child;

/// `board.log` override.
const BOARD_LOG_ENV: &str = "PIXEL_AGENTS_BOARD_LOG";

/// What the host runs.
#[derive(Debug, Clone)]
pub struct Config {
    /// Node executable.
    pub node: OsString,
    /// `dist/cli.js`.
    pub script: PathBuf,
    /// Flags passed through to `dist/cli.js`.
    pub args: HostArgs,
    /// `board.log`; `None` disables the copy.
    pub log: Option<PathBuf>,
    /// Windows: start Node without a console window (GUI hosts).
    pub hide_console: bool,
}

/// Runs the board until it exits for good; returns the exit code for the host.
///
/// Dropping the returned future kills the board (and, on Windows, every
/// process in its Job Object).
///
/// # Errors
///
/// The script is missing, the RPC endpoint cannot be opened, or the board
/// cannot be spawned or contained.
pub async fn run(config: Config) -> io::Result<i32> {
    if !config.script.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} not found", config.script.display()),
        ));
    }
    let endpoint = Endpoint::fresh()?;
    let secret = Secret::generate()?;
    // Only the services listed in PIXEL_AGENTS_RUST_SERVICES are served; Node
    // inherits the same list and swaps in a stub for exactly those. The
    // endpoint, its DACL and the handshake are live even when none is listed.
    let listed = std::env::var(pa_services::RUST_SERVICES_ENV).unwrap_or_default();
    let (registry, hooks) = pa_services::register_slices(Registry::new(), &listed);
    let options = ServeOptions {
        close_wait: Some(CLOSE_WAIT),
        ..ServeOptions::default()
    };
    let _rpc = RpcServer::serve_with(&endpoint, secret.clone(), registry, options)?;
    // cli.ts deletes these from its env first thing (takeRustRpcEnv), so the
    // agent children it spawns never inherit the secret.
    let rpc_env = vec![
        ("PIXEL_AGENTS_RPC", endpoint.as_str().to_owned()),
        ("PIXEL_AGENTS_RPC_SECRET", secret.expose().to_owned()),
        // Node asks this host about a rust-instance.lock naming this pid; its
        // parent pid can be a shim (node.cmd) instead.
        ("PIXEL_AGENTS_RPC_HOST_PID", std::process::id().to_string()),
    ];
    child::supervise(child::Config {
        node: config.node,
        script: config.script,
        args: config.args,
        rpc_env,
        log: config.log,
        hide_console: config.hide_console,
        hooks: Arc::new(hooks),
        timing: child::Timing::default(),
    })
    .await
}

/// `%LOCALAPPDATA%/omp-control-room/board.log` on Windows,
/// `~/.local/state/omp-control-room/board.log` elsewhere
/// (`PIXEL_AGENTS_BOARD_LOG` overrides both).
#[must_use]
pub fn board_log_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(BOARD_LOG_ENV) {
        return Some(PathBuf::from(path));
    }
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?)
            .join(".local")
            .join("state")
    };
    Some(base.join("omp-control-room").join("board.log"))
}
