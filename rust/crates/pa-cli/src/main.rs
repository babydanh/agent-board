//! `pixel-agents`: the board host binary. Until the final phase it launches the
//! Node server (`node dist/cli.js`) as its child with every flag passed
//! through, supervises it and opens the RPC endpoint services will use.

mod args;
mod child;

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use pa_rpc::{Endpoint, Registry, RpcServer, Secret};

/// Node executable override (default: `node` from PATH).
const NODE_ENV: &str = "PIXEL_AGENTS_NODE";
/// `dist/cli.js` override (default: the bundle in this repository).
const CLI_JS_ENV: &str = "PIXEL_AGENTS_CLI_JS";
/// `board.log` override.
const BOARD_LOG_ENV: &str = "PIXEL_AGENTS_BOARD_LOG";
/// Services served by Rust; the RPC env is only handed to Node when this is non-empty.
const RUST_SERVICES_ENV: &str = "PIXEL_AGENTS_RUST_SERVICES";
/// The Node bundle next to this source tree (dev and CI builds).
const REPO_CLI_JS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../dist/cli.js");

fn main() -> ExitCode {
    let args = args::HostArgs::parse(std::env::args_os().skip(1).collect());
    let result = tokio::runtime::Runtime::new().and_then(|runtime| runtime.block_on(run(args)));
    match result {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            eprintln!("[Pixel Agents] host failed: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: args::HostArgs) -> io::Result<i32> {
    let endpoint = Endpoint::fresh()?;
    let secret = Secret::generate()?;
    // No service is ported yet: the registry is empty, but the endpoint, its
    // DACL and the handshake are live from the first release of the host.
    let _rpc = RpcServer::serve(&endpoint, secret.clone(), Registry::new())?;
    let services = std::env::var(RUST_SERVICES_ENV).unwrap_or_default();
    // Node passes its env to agent children; until cli.ts consumes and deletes
    // these (takeRustRpcEnv, wired with the first ported service), they are
    // withheld.
    let rpc_env = (!services.trim().is_empty()).then(|| {
        vec![
            ("PIXEL_AGENTS_RPC", endpoint.as_str().to_owned()),
            ("PIXEL_AGENTS_RPC_SECRET", secret.expose().to_owned()),
        ]
    });
    let config = child::Config {
        node: std::env::var_os(NODE_ENV).unwrap_or_else(|| OsString::from("node")),
        script: std::env::var_os(CLI_JS_ENV)
            .map_or_else(|| PathBuf::from(REPO_CLI_JS), PathBuf::from),
        args,
        rpc_env,
        log: board_log_path(),
    };
    if !config.script.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "{} not found; build it with `node esbuild.js` or set {CLI_JS_ENV}",
                config.script.display()
            ),
        ));
    }
    child::supervise(config).await
}

/// `%LOCALAPPDATA%/omp-control-room/board.log` on Windows,
/// `~/.local/state/omp-control-room/board.log` elsewhere.
fn board_log_path() -> Option<PathBuf> {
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
