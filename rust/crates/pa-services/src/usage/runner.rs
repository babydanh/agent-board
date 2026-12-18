//! Process boundary of the usage reads and the OMP command lookup.
//!
//! The command comes from Node by a reverse call on every read
//! (`usage.command`, `resolveNativeLaunch` stays in Node until 3.2).
//! `run` has `execFile` semantics: argv only, no shell, no console window, a
//! kill on timeout, 8 MiB per stream, and it never fails: what Node's
//! callback would report as an error becomes a result.

use std::process::Stdio;
use std::time::Duration;

use pa_rpc::{Hub, RpcError};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

use super::error::{Code, UsageError};
use super::fields::{array_field, field};
use super::redact::{MESSAGE_MAX_LEN, redact_quota_text};

/// Longest wait for Node's answer to `usage.command`.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// `maxBuffer` of `defaultQuotaRunner`, per stream.
const MAX_BUFFER: u64 = 8 * 1024 * 1024;

/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `QuotaRunnerResult`: `exit_code` is `None` when the process never exited normally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunResult {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) exit_code: Option<i64>,
    pub(crate) timed_out: bool,
}

/// The OMP command Node resolved, and the workspace the reads run in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OmpCommand {
    pub(crate) file: String,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: String,
}

/// Runs `file argv` in `cwd`; see the module doc.
pub(crate) async fn run(file: &str, argv: &[String], cwd: &str, timeout: Duration) -> RunResult {
    let spawn_failed = RunResult {
        stdout: String::new(),
        stderr: String::new(),
        exit_code: None,
        timed_out: false,
    };
    let mut command = Command::new(file);
    command
        .args(argv)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Setting PATH makes Windows search it before System32, as Node does (see voice.rs).
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    // A spawn failure (missing file, bad cwd) is a result with no exit code, as in Node.
    let Ok(mut child) = command.spawn() else {
        return spawn_failed;
    };
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return spawn_failed;
    };
    let work = async {
        let (status, out, err) = tokio::join!(
            child.wait(),
            read_capped(stdout, MAX_BUFFER),
            read_capped(stderr, MAX_BUFFER)
        );
        (status.ok().and_then(|status| status.code()), out, err)
    };
    // Dropping `work` on timeout drops the child, and `kill_on_drop` ends it.
    let Ok((code, out, err)) = tokio::time::timeout(timeout, work).await else {
        return RunResult {
            timed_out: true,
            ..spawn_failed
        };
    };
    RunResult {
        stdout: out.text,
        stderr: err.text,
        exit_code: if out.overflow || err.overflow {
            None
        } else {
            code.map(i64::from)
        },
        // Output past `maxBuffer` kills the child in Node, which reports it as killed.
        timed_out: out.overflow || err.overflow,
    }
}

/// What one stream gave: its text, and whether it was longer than the cap.
pub(crate) struct Captured {
    pub(crate) text: String,
    pub(crate) overflow: bool,
}

/// Reads at most `cap` bytes (`maxBuffer`). Past that the pipe is dropped, so a chatty child
/// fails its next write and ends, and the result is marked.
pub(crate) async fn read_capped(stream: impl AsyncRead + Unpin, cap: u64) -> Captured {
    let mut bytes = Vec::new();
    let mut limited = stream.take(cap.saturating_add(1));
    // A read error keeps what arrived, as the callback of `execFile` would hand it over.
    let _ = limited.read_to_end(&mut bytes).await;
    let overflow = u64::try_from(bytes.len()).is_ok_and(|len| len > cap);
    if overflow {
        bytes.truncate(usize::try_from(cap).unwrap_or(usize::MAX));
    }
    Captured {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        overflow,
    }
}

/// The command from Node's reply to `usage.command`.
///
/// # Errors
/// The reason, when the reply is not `{file, args, cwd}`.
pub(crate) fn command_from_reply(reply: &Value) -> Result<OmpCommand, String> {
    let Some(file) = field(reply, "file").as_str() else {
        return Err("the command reply has no file".to_owned());
    };
    let Some(cwd) = field(reply, "cwd").as_str() else {
        return Err("the command reply has no cwd".to_owned());
    };
    Ok(OmpCommand {
        file: file.to_owned(),
        args: array_field(reply, "args")
            .iter()
            .filter_map(|arg| arg.as_str().map(str::to_owned))
            .collect(),
        cwd: cwd.to_owned(),
    })
}

/// The message Node's rehydrated error carries: a service error's own text, else the wire text.
fn reason_of(error: &RpcError) -> String {
    match error {
        RpcError::Service { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

fn unavailable(reason: &str) -> UsageError {
    UsageError::plain(
        Code::Unavailable,
        redact_quota_text(
            &format!("Không chạy được lệnh OMP: {reason}"),
            MESSAGE_MAX_LEN,
        ),
    )
}

/// `resolveOmpCommand`: Node's command, or `usage_unavailable` when it cannot be had.
///
/// # Errors
/// `usage_unavailable`: the reverse call failed, or the command has no executable.
pub(crate) async fn resolve_omp_command(hub: &Hub) -> Result<OmpCommand, UsageError> {
    // No lock is held across this call: Node may take a while to answer.
    let reply = hub
        .call("usage.command", json!([]), COMMAND_TIMEOUT)
        .await
        .map_err(|error| unavailable(&reason_of(&error)))?;
    let command = command_from_reply(&reply).map_err(|reason| unavailable(&reason))?;
    if command.file.trim().is_empty() {
        return Err(UsageError::plain(
            Code::Unavailable,
            "Không chạy được lệnh OMP: chưa có tệp thực thi.",
        ));
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_exe() -> String {
        std::env::current_exe().map_or_else(
            |_| String::new(),
            |path| path.to_string_lossy().into_owned(),
        )
    }

    fn cwd() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    #[test]
    fn command_should_be_read_from_the_reply() {
        let reply = json!({"file": "node", "args": ["omp.cjs"], "cwd": "/w"});
        assert_eq!(
            command_from_reply(&reply),
            Ok(OmpCommand {
                file: "node".to_owned(),
                args: vec!["omp.cjs".to_owned()],
                cwd: "/w".to_owned()
            })
        );
    }

    #[test]
    fn command_should_be_refused_without_a_file() {
        assert!(command_from_reply(&json!({"args": [], "cwd": "/w"})).is_err());
    }

    #[test]
    fn reason_should_be_the_message_of_a_service_error() {
        let error = RpcError::service("Error", None, "no bundled omp");
        assert_eq!(reason_of(&error), "no bundled omp");
    }

    #[test]
    fn reason_should_be_the_wire_text_of_a_transport_error() {
        assert_eq!(reason_of(&RpcError::Disconnected), "rpc connection closed");
    }

    #[test]
    fn unavailable_should_carry_the_node_message() {
        assert_eq!(
            unavailable("no bundled omp").message,
            "Không chạy được lệnh OMP: no bundled omp"
        );
    }

    #[tokio::test]
    async fn resolve_should_report_unavailable_without_a_peer() {
        let error = resolve_omp_command(&Hub::default()).await.unwrap_err();
        assert_eq!(error.code, Code::Unavailable);
        assert_eq!(
            error.message,
            "Không chạy được lệnh OMP: no rpc peer is connected"
        );
    }

    #[tokio::test]
    async fn run_should_report_a_zero_exit() {
        let result = run(
            &test_exe(),
            &["--list".to_owned()],
            &cwd(),
            Duration::from_secs(30),
        )
        .await;
        assert_eq!(result.exit_code, Some(0), "{result:?}");
    }

    #[tokio::test]
    async fn run_should_capture_stdout() {
        let result = run(
            &test_exe(),
            &["--list".to_owned()],
            &cwd(),
            Duration::from_secs(30),
        )
        .await;
        assert!(result.stdout.contains(": test"), "{result:?}");
    }

    #[tokio::test]
    async fn run_should_report_a_failing_exit_code() {
        let args = ["--no-such-flag-for-the-test-harness".to_owned()];
        let result = run(&test_exe(), &args, &cwd(), Duration::from_secs(30)).await;
        assert!(result.exit_code.is_some_and(|code| code != 0), "{result:?}");
    }

    #[tokio::test]
    async fn run_should_report_a_missing_program_as_no_exit_code() {
        let result = run(
            "pa-no-such-program-xyz",
            &[],
            &cwd(),
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(
            result,
            RunResult {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: None,
                timed_out: false
            }
        );
    }
}
