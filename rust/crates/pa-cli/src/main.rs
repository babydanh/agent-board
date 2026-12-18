//! `pixel-agents`: the board host binary. A thin main around
//! [`pa_cli::host::run`].

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use pa_cli::HostArgs;
use pa_cli::host::{self, Config};

/// Node executable override (default: `node` from PATH).
const NODE_ENV: &str = "PIXEL_AGENTS_NODE";
/// `dist/cli.js` override (default: the bundle in this repository).
const CLI_JS_ENV: &str = "PIXEL_AGENTS_CLI_JS";
/// The Node bundle next to this source tree (dev and CI builds).
const REPO_CLI_JS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../dist/cli.js");

fn main() -> ExitCode {
    let config = Config {
        node: std::env::var_os(NODE_ENV).unwrap_or_else(|| OsString::from("node")),
        script: std::env::var_os(CLI_JS_ENV)
            .map_or_else(|| PathBuf::from(REPO_CLI_JS), PathBuf::from),
        args: HostArgs::parse(std::env::args_os().skip(1).collect()),
        log: host::board_log_path(),
        hide_console: false,
    };
    if !config.script.is_file() {
        eprintln!(
            "[Pixel Agents] host failed: {} not found; build it with `node esbuild.js` or set {CLI_JS_ENV}",
            config.script.display()
        );
        return ExitCode::FAILURE;
    }
    let result =
        tokio::runtime::Runtime::new().and_then(|runtime| runtime.block_on(host::run(config)));
    match result {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            eprintln!("[Pixel Agents] host failed: {error}");
            ExitCode::FAILURE
        }
    }
}
