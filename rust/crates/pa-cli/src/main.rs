//! `pixel-agents`: the board host binary. A thin main around
//! [`pa_cli::host::run`] (`--engine node`, the default) or
//! [`pa_server::engine::run_with`] (`--engine rust`, task 3.10 a: the Rust
//! front door, no Node child). `pixel-agents board …` is the agent's CLI
//! ([`pa_cli::board`]), which only talks to a running board. `pixel-agents orchestra` serves the
//! Orchestra page ([`pa_server::orchestra`]) without the board.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use pa_cli::host::{self, Config};
use pa_cli::{HostArgs, OrchestraArgs};

/// Node executable override (default: `node` from PATH).
const NODE_ENV: &str = "PIXEL_AGENTS_NODE";
/// `dist/cli.js` override (default: the bundle in this repository).
const CLI_JS_ENV: &str = "PIXEL_AGENTS_CLI_JS";
/// The Node bundle next to this source tree (dev and CI builds).
const REPO_CLI_JS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../dist/cli.js");

/// Which process owns the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Engine {
    /// The Node board as a supervised child (`dist/cli.js`).
    Node,
    /// The Rust front door in this process.
    Rust,
}

/// Takes every `--engine <rust|node>` pair and `--engine=<rust|node>` out of
/// argv (the last one wins);
/// the rest goes to the board unchanged.
fn split_engine(args: Vec<OsString>) -> Result<(Engine, Vec<OsString>), String> {
    let mut engine = Engine::Node;
    let mut rest = Vec::with_capacity(args.len());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let value = if arg == "--engine" {
            args.next()
                .ok_or_else(|| "Missing value for --engine: expected rust or node.".to_owned())?
        } else if let Some(value) = arg.to_str().and_then(|a| a.strip_prefix("--engine=")) {
            OsString::from(value)
        } else {
            rest.push(arg);
            continue;
        };
        engine = match value.to_str() {
            Some("rust") => Engine::Rust,
            Some("node") => Engine::Node,
            _ => {
                return Err(format!(
                    "Invalid --engine \"{}\": expected rust or node.",
                    value.to_string_lossy()
                ));
            }
        };
    }
    Ok((engine, rest))
}

fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// `--engine rust`: the front door of `pa-server` serves the board itself.
fn run_rust(script: &std::path::Path, argv: Vec<OsString>) -> ExitCode {
    let Some(home) = pa_server::engine::home_dir() else {
        eprintln!("[Pixel Agents] host failed: no home directory (USERPROFILE or HOME)");
        return ExitCode::FAILURE;
    };
    let launch = pa_server::engine::Launch {
        argv: argv
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect(),
        home,
        dist_root: script.parent().map_or_default(std::path::Path::to_path_buf),
    };
    let stop = pa_server::engine::stop_signal();
    match tokio::runtime::Runtime::new() {
        Ok(runtime) => exit_code(runtime.block_on(pa_server::engine::run_with(launch, stop))),
        Err(error) => {
            eprintln!("[Pixel Agents] host failed: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `pixel-agents board …`: prints the answer, or the message on stderr with exit 1.
fn run_board(argv: &[String]) -> ExitCode {
    let Some(home) = pa_server::engine::home_dir() else {
        eprintln!("Không có thư mục home (USERPROFILE hoặc HOME).");
        return ExitCode::FAILURE;
    };
    let cwd = std::env::current_dir().unwrap_or_default();
    let pane = std::env::var("HERDR_PANE_ID").ok();
    match pa_cli::board::run(argv, pane.as_deref(), &cwd, &home) {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// `pixel-agents orchestra [--port N] [--home DIR]`: prints the page's address, serves until stopped.
fn run_orchestra(argv: &[OsString]) -> Result<(), String> {
    let options = OrchestraArgs::parse(argv)?;
    let home = options.home.or_else(pa_server::engine::home_dir);
    let home = home.ok_or("Không có thư mục home (USERPROFILE hoặc HOME)")?;
    let static_dir = script_path().with_file_name("orchestra");
    let mut config = pa_server::orchestra::Config::new(home, static_dir);
    config.port = options.port;
    let stop = pa_server::engine::stop_signal();
    let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
    runtime.block_on(async {
        let server = pa_server::orchestra::serve(config).await;
        let server = server.map_err(|error| error.to_string())?;
        println!("{}", server.token_url);
        stop.await;
        server.shutdown().await;
        Ok(())
    })
}

fn script_path() -> PathBuf {
    std::env::var_os(CLI_JS_ENV).map_or_else(|| PathBuf::from(REPO_CLI_JS), PathBuf::from)
}

fn main() -> ExitCode {
    let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
    if raw.first().is_some_and(|a| a == "board") {
        let argv: Vec<String> = raw[1..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        return run_board(&argv);
    }
    if raw.first().is_some_and(|a| a == "orchestra") {
        return match run_orchestra(&raw[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("[Orchestra] {message}");
                ExitCode::FAILURE
            }
        };
    }
    let (engine, argv) = match split_engine(raw) {
        Ok(split) => split,
        Err(message) => {
            eprintln!("[Pixel Agents] {message}");
            return ExitCode::FAILURE;
        }
    };
    let script = script_path();
    if engine == Engine::Rust {
        return run_rust(&script, argv);
    }
    let config = Config {
        node: std::env::var_os(NODE_ENV).unwrap_or_else(|| OsString::from("node")),
        script,
        args: HostArgs::parse(argv),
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
        Ok(code) => exit_code(code),
        Err(error) => {
            eprintln!("[Pixel Agents] host failed: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn engine_defaults_to_node_and_keeps_every_other_argument() {
        assert_eq!(
            split_engine(os(&["--port", "4000"])).unwrap(),
            (Engine::Node, os(&["--port", "4000"]))
        );
    }

    #[test]
    fn engine_is_taken_from_any_position_and_removed() {
        let (engine, rest) =
            split_engine(os(&["--port", "4000", "--engine", "rust", "--no-terminal"])).unwrap();
        assert_eq!(
            (engine, rest),
            (Engine::Rust, os(&["--port", "4000", "--no-terminal"]))
        );
        let (engine, rest) = split_engine(os(&["--engine", "rust", "--engine", "node"])).unwrap();
        assert_eq!((engine, rest), (Engine::Node, os(&[])), "the last one wins");
    }

    #[test]
    fn engine_also_takes_the_equals_form() {
        // The contract launcher turns a bare `rust` argument into the repo's rust/ folder.
        let (engine, rest) = split_engine(os(&["--engine=rust", "--port", "4000"])).unwrap();
        assert_eq!((engine, rest), (Engine::Rust, os(&["--port", "4000"])));
        assert_eq!(
            split_engine(os(&["--engine="])).unwrap_err(),
            "Invalid --engine \"\": expected rust or node."
        );
    }

    #[test]
    fn a_bad_or_missing_engine_is_an_error() {
        assert_eq!(
            split_engine(os(&["--engine", "deno"])).unwrap_err(),
            "Invalid --engine \"deno\": expected rust or node."
        );
        assert_eq!(
            split_engine(os(&["--engine"])).unwrap_err(),
            "Missing value for --engine: expected rust or node."
        );
    }
}
