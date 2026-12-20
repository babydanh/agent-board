//! The board flags under `--engine rust`: a port of `parseArgs` in
//! `server/src/cli.ts`, same arity, same messages, same `Number()` reading of
//! `--port`.
//!
//! Scope: one parse per process start.

use crate::auth;

/// `COMPANY_DEFAULT_WORKSPACE_PATH` (`server/src/company/constants.ts`).
pub const COMPANY_DEFAULT_WORKSPACE_PATH: &str = "D:\\Duancanhan\\Project_QuanLyGiaiDau";
const MIN_PORT: f64 = 1.0;
const MAX_PORT: f64 = 65_535.0;

/// The board command line.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one field per cli.ts flag")]
pub struct BoardArgs {
    /// `--port`; `None` = OS-assigned.
    pub port: Option<u16>,
    /// `--host` (default `127.0.0.1`).
    pub host: String,
    /// `--workspace`.
    pub workspace: String,
    /// False with `--no-terminal`.
    pub terminal: bool,
    /// `--allowed-host` values as given (validated).
    pub allowed_hosts: Vec<String>,
    /// `--rotate-token`.
    pub rotate_token: bool,
    /// False with `--no-browser-reaper`.
    pub browser_reaper: bool,
    /// `--hide-token`.
    pub hide_token: bool,
}

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    /// Start the board.
    Run(BoardArgs),
    /// `--help`: print [`usage`] and exit 0.
    Help,
}

/// The `--help` text of `cli.ts`.
#[must_use]
pub fn usage() -> String {
    format!(
        "Usage: pixel-agents [options]

Options:
  --port, -p <number>   Port to listen on (default: OS-assigned ephemeral port)
  --host <string>       Host to bind to (default: 127.0.0.1)
  --workspace <path>    Company workspace (default: {COMPANY_DEFAULT_WORKSPACE_PATH})
  --allowed-host <name> Also accept the tokened URL at this host name, e.g. a
                        reverse proxy's (Tailscale Serve). Repeatable. Without
                        it, only localhost and a specific --host are privileged
  --rotate-token        Replace the server token. Every URL that carried the
                        old one (bookmarks, other devices) stops working
  --no-terminal         Disable the embedded terminal (watch agents only; no
                        launching or attaching from the browser)
  --no-browser-reaper   Leave idle omp headless browsers running (default: stop
                        those with no open page for 10 minutes)
  --hide-token          Print the start URL without its token (the token stays in
                        ~/.pixel-agents/standalone-token), for output kept in a log
  --help                Show this help message"
    )
}

/// JavaScript `Number(text)` for the cases a port can take: trimmed, empty is
/// 0, `0x`/`0o`/`0b` prefixes, decimal with exponent; `None` is NaN.
fn js_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(0.0);
    }
    let radix = |prefix: &str, base: u32| {
        trimmed
            .strip_prefix(prefix)
            .or_else(|| trimmed.strip_prefix(&prefix.to_uppercase()))
            .map(|digits| u32::from_str_radix(digits, base).ok().map(f64::from))
    };
    if let Some(value) = radix("0x", 16)
        .or_else(|| radix("0o", 8))
        .or_else(|| radix("0b", 2))
    {
        return value;
    }
    let lowered = trimmed.trim_start_matches(['+', '-']).to_ascii_lowercase();
    if lowered.starts_with("inf") || lowered.starts_with("nan") {
        // Rust reads "inf"/"nan"; JavaScript reads only "Infinity", never an integer anyway.
        return None;
    }
    trimmed.parse::<f64>().ok()
}

fn port_value(flag: &str, raw: Option<&String>) -> Result<u16, String> {
    let Some(raw) = raw else {
        return Err(format!(
            "Missing value for {flag}: expected an integer between 1 and 65535."
        ));
    };
    js_number(raw)
        .filter(|n| n.fract() == 0.0 && (MIN_PORT..=MAX_PORT).contains(n))
        .and_then(|n| format!("{n}").parse::<u16>().ok())
        .ok_or_else(|| format!("Invalid --port \"{raw}\": must be an integer between 1 and 65535."))
}

fn allowed_host_value(raw: Option<&String>) -> Result<String, String> {
    let name = auth::normalize_hostname(raw.map(String::as_str));
    match (raw, name) {
        (Some(raw), Some(name)) if !auth::WILDCARD_HOSTNAMES.contains(&name.as_str()) => {
            Ok(raw.clone())
        }
        (None, _) => Err(
            "Missing value for --allowed-host: expected a host name, e.g. my-mac.tailnet.ts.net."
                .to_owned(),
        ),
        (Some(raw), _) => Err(format!(
            "Invalid --allowed-host \"{raw}\": expected a host name, e.g. my-mac.tailnet.ts.net."
        )),
    }
}

/// Reads argv (without the program name and without `--engine`) as
/// `parseArgs` does: flags in order, unknown arguments ignored, `--help`
/// returns at once.
///
/// # Errors
///
/// The message `cli.ts` prints for an invalid `--port`, `--workspace` or
/// `--allowed-host`.
pub fn parse(argv: &[String]) -> Result<Parsed, String> {
    let mut out = BoardArgs {
        port: None,
        host: "127.0.0.1".to_owned(),
        workspace: COMPANY_DEFAULT_WORKSPACE_PATH.to_owned(),
        terminal: true,
        allowed_hosts: Vec::new(),
        rotate_token: false,
        browser_reaper: true,
        hide_token: false,
    };
    let mut i = 0;
    while i < argv.len() {
        let next = argv.get(i + 1);
        match argv[i].as_str() {
            flag @ ("--port" | "-p") => {
                out.port = Some(port_value(flag, next)?);
                i += 1;
            }
            "--host" if next.is_some_and(|h| !h.is_empty()) => {
                if let Some(host) = next {
                    out.host.clone_from(host);
                }
                i += 1;
            }
            "--workspace" => {
                let workspace = next.filter(|w| !w.trim().is_empty() && !w.starts_with("--"));
                let Some(workspace) = workspace else {
                    return Err(
                        "Missing value for --workspace: expected a directory path.".to_owned()
                    );
                };
                out.workspace.clone_from(workspace);
                i += 1;
            }
            "--allowed-host" => {
                out.allowed_hosts.push(allowed_host_value(next)?);
                i += 1;
            }
            "--rotate-token" => out.rotate_token = true,
            "--no-terminal" => out.terminal = false,
            "--no-browser-reaper" => out.browser_reaper = false,
            "--hide-token" => out.hide_token = true,
            "--help" => return Ok(Parsed::Help),
            _ => {}
        }
        i += 1;
    }
    Ok(Parsed::Run(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_list(list: &[&str]) -> Result<Parsed, String> {
        parse(&list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
    }

    fn run(list: &[&str]) -> BoardArgs {
        match parse_list(list) {
            Ok(Parsed::Run(args)) => args,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    #[test]
    fn defaults_match_cli_ts() {
        let args = run(&[]);
        assert_eq!(args.port, None);
        assert_eq!(args.host, "127.0.0.1");
        assert_eq!(args.workspace, COMPANY_DEFAULT_WORKSPACE_PATH);
        assert!(args.terminal && args.browser_reaper && !args.rotate_token && !args.hide_token);
        assert_eq!(args.allowed_hosts.len(), 0);
    }

    #[test]
    fn flags_are_read_with_node_arity() {
        let args = run(&[
            "--port",
            "3197",
            "--host",
            "0.0.0.0",
            "--workspace",
            "C:/w",
            "--allowed-host",
            "B.example",
            "--rotate-token",
            "--no-terminal",
            "--no-browser-reaper",
            "--hide-token",
            "--unknown",
        ]);
        assert_eq!(args.port, Some(3197));
        assert_eq!(args.host, "0.0.0.0");
        assert_eq!(args.workspace, "C:/w");
        assert_eq!(args.allowed_hosts, ["B.example"]);
        assert!(args.rotate_token && !args.terminal && !args.browser_reaper && args.hide_token);
        assert_eq!(run(&["-p", " 0x10 "]).port, Some(16), "Number() semantics");
        assert_eq!(run(&["--port", "1e3"]).port, Some(1000));
        // An empty --host value is not consumed and leaves the default.
        assert_eq!(run(&["--host", "", "--no-terminal"]).host, "127.0.0.1");
    }

    #[test]
    fn invalid_ports_use_the_node_messages() {
        for value in ["not-a-number", "0", "65536", "3.5", "", "Infinity"] {
            let error = parse_list(&["--port", value]).err().unwrap_or_default();
            assert_eq!(
                error,
                format!("Invalid --port \"{value}\": must be an integer between 1 and 65535.")
            );
        }
        assert_eq!(
            parse_list(&["-p"]).err().unwrap_or_default(),
            "Missing value for -p: expected an integer between 1 and 65535."
        );
    }

    #[test]
    fn workspace_and_allowed_host_errors() {
        for list in [
            &["--workspace"][..],
            &["--workspace", "  "],
            &["--workspace", "--x"],
        ] {
            assert_eq!(
                parse_list(list).err().unwrap_or_default(),
                "Missing value for --workspace: expected a directory path."
            );
        }
        assert_eq!(
            parse_list(&["--allowed-host"]).err().unwrap_or_default(),
            "Missing value for --allowed-host: expected a host name, e.g. my-mac.tailnet.ts.net."
        );
        for bad in ["0.0.0.0", "evil@x", ""] {
            assert_eq!(
                parse_list(&["--allowed-host", bad])
                    .err()
                    .unwrap_or_default(),
                format!(
                    "Invalid --allowed-host \"{bad}\": expected a host name, e.g. my-mac.tailnet.ts.net."
                )
            );
        }
    }

    #[test]
    fn help_wins_from_where_it_appears() {
        assert!(matches!(
            parse_list(&["--no-terminal", "--help", "--port", "x"]),
            Ok(Parsed::Help)
        ));
        assert!(parse_list(&["--port", "x", "--help"]).is_err());
        for flag in [
            "--port, -p",
            "--host",
            "--workspace",
            "--allowed-host",
            "--rotate-token",
            "--no-terminal",
            "--no-browser-reaper",
            "--hide-token",
            "--help",
        ] {
            assert!(usage().contains(flag), "{flag}");
        }
        assert!(usage().starts_with("Usage: pixel-agents [options]"));
    }
}
