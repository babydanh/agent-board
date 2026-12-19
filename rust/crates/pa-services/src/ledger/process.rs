//! The ledger's process boundary (`processRunner.ts`): `execFile` semantics.
//! Argv only, never a shell, no console window, a kill on timeout, and output
//! bounded per stream; it never fails: what Node reports as an error becomes a
//! result.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::mpsc;

/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How one run is bounded and judged.
#[derive(Debug, Clone)]
pub(crate) struct RunOptions<'a> {
    pub(crate) cwd: Option<&'a Path>,
    pub(crate) timeout: Duration,
    /// Exit codes that count as success.
    pub(crate) ok_codes: &'a [i64],
    /// Output past this many bytes (per stream) ends the run and is flagged `truncated`.
    pub(crate) max_bytes: usize,
    /// Variables set on top of the inherited environment.
    pub(crate) env: &'a [(&'a str, &'a str)],
}

/// `ProcessResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunResult {
    /// Not timed out, spawned, and exited with an ok code. Output overflow counts as ok.
    pub(crate) ok: bool,
    /// Exit code, or `None` when the process never exited normally.
    pub(crate) code: Option<i64>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) timed_out: bool,
    pub(crate) truncated: bool,
}

/// Runs `program[0]` with `program[1..]` then `args`.
pub(crate) async fn run(
    program: &[String],
    args: &[String],
    options: &RunOptions<'_>,
) -> RunResult {
    let failed = |message: String| RunResult {
        ok: false,
        code: None,
        stdout: String::new(),
        stderr: message,
        timed_out: false,
        truncated: false,
    };
    let Some((file, lead)) = program.split_first() else {
        return failed("no program to run".to_owned());
    };
    let mut command = Command::new(file);
    command
        .args(lead)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = options.cwd {
        command.current_dir(cwd);
    }
    for (key, value) in options.env {
        command.env(key, value);
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failed(format!("spawn {file} failed: {error}")),
    };
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return failed(format!("spawn {file} failed: no pipes"));
    };
    let (overflow_tx, mut overflow_rx) = mpsc::channel::<()>(2);
    let cap = options.max_bytes;
    let reads = async {
        tokio::join!(
            read_capped(stdout, cap, overflow_tx.clone()),
            read_capped(stderr, cap, overflow_tx)
        )
    };
    let wait = async {
        // Output past the cap kills the child at once, as `maxBuffer` does in Node.
        tokio::select! {
            status = child.wait() => status,
            Some(()) = overflow_rx.recv() => {
                let _ = child.start_kill();
                child.wait().await
            }
        }
    };
    // Dropping the work on timeout drops the child, and `kill_on_drop` ends it.
    let Ok(((out, err), status)) =
        tokio::time::timeout(options.timeout, async { tokio::join!(reads, wait) }).await
    else {
        return RunResult {
            timed_out: true,
            ..failed(String::new())
        };
    };
    let overflow = out.1 || err.1;
    let code = if overflow {
        None
    } else {
        status.ok().and_then(|status| status.code()).map(i64::from)
    };
    RunResult {
        ok: overflow || code.is_some_and(|code| options.ok_codes.contains(&code)),
        code,
        stdout: out.0,
        stderr: err.0,
        timed_out: false,
        truncated: overflow,
    }
}

/// Reads at most `cap` bytes; past that it signals `overflow` and stops reading.
async fn read_capped(
    stream: impl AsyncRead + Unpin,
    cap: usize,
    overflow: mpsc::Sender<()>,
) -> (String, bool) {
    let mut bytes = Vec::new();
    let limit = u64::try_from(cap).unwrap_or(u64::MAX).saturating_add(1);
    // A read error keeps what arrived, as `execFile`'s callback would hand it over.
    let _ = stream.take(limit).read_to_end(&mut bytes).await;
    let over = bytes.len() > cap;
    if over {
        bytes.truncate(cap);
        let _ = overflow.send(()).await;
    }
    (String::from_utf8_lossy(&bytes).into_owned(), over)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_exe() -> Vec<String> {
        vec![std::env::current_exe().map_or_default(|path| path.to_string_lossy().into_owned())]
    }

    fn options(max_bytes: usize) -> RunOptions<'static> {
        RunOptions {
            cwd: None,
            timeout: Duration::from_secs(60),
            ok_codes: &[0],
            max_bytes,
            env: &[],
        }
    }

    #[tokio::test]
    async fn run_should_be_ok_on_a_zero_exit() {
        let result = run(&test_exe(), &["--list".to_owned()], &options(1 << 20)).await;
        assert!(result.ok && result.code == Some(0), "{result:?}");
    }

    #[tokio::test]
    async fn run_should_flag_output_past_the_cap_as_truncated_and_ok() {
        let result = run(&test_exe(), &["--list".to_owned()], &options(4)).await;
        assert!(
            result.ok && result.truncated && result.stdout.len() == 4,
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn run_should_flag_stderr_past_the_cap_as_truncated() {
        let args = ["--no-such-flag-for-the-test-harness".to_owned()];
        let result = run(&test_exe(), &args, &options(4)).await;
        assert!(
            result.truncated && result.stderr.len() == 4 && result.stdout.is_empty(),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn run_should_report_a_missing_program_without_a_code() {
        let result = run(&["pa-no-such-program-xyz".to_owned()], &[], &options(16)).await;
        assert!(
            !result.ok && result.code.is_none() && !result.stderr.is_empty(),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn run_should_not_be_ok_on_an_unlisted_exit_code() {
        let args = ["--no-such-flag-for-the-test-harness".to_owned()];
        let result = run(&test_exe(), &args, &options(1 << 20)).await;
        assert!(
            !result.ok && result.code.is_some_and(|code| code != 0),
            "{result:?}"
        );
    }
}
