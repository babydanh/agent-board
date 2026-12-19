//! Runs a program the way the library's Node code runs `execFile`: no shell, a timeout, a cap on each
//! output stream, no console window on Windows. A numeric exit status is an answer; a program that
//! cannot start, runs past its timeout, prints too much or is killed is a failure.

use std::ffi::OsStr;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;

/// `CREATE_NO_WINDOW`: Node's `windowsHide`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What a finished program printed and how it ended.
#[derive(Debug)]
pub(crate) struct Output {
    /// The exit status.
    pub(crate) code: i32,
    /// Standard output, decoded as UTF-8 (lossy).
    pub(crate) stdout: String,
    /// Standard error, decoded as UTF-8 (lossy).
    pub(crate) stderr: String,
}

/// Why no answer came back (`execFile` rejects with these; the library reports all alike).
#[derive(Debug)]
pub(crate) enum ExecError {
    /// The program could not be started.
    Spawn,
    /// It ran past the timeout and was stopped.
    Timeout,
    /// A stream grew past the cap and the program was stopped.
    TooMuchOutput,
    /// It ended without an exit status (killed by a signal) or its output could not be read.
    Aborted,
}

/// Reads `stream` to its end, failing as soon as it holds more than `cap` bytes.
async fn read_capped(mut stream: impl AsyncRead + Unpin, cap: usize) -> Result<Vec<u8>, ExecError> {
    let mut bytes = Vec::new();
    let mut chunk = vec![0_u8; 8192];
    loop {
        let read = stream
            .read(&mut chunk)
            .await
            .map_err(|_| ExecError::Aborted)?;
        if read == 0 {
            return Ok(bytes);
        }
        bytes.extend_from_slice(&chunk[..read]);
        if bytes.len() > cap {
            return Err(ExecError::TooMuchOutput);
        }
    }
}

/// Runs `program` with `args`.
pub(crate) async fn run<S: AsRef<OsStr>>(
    program: impl AsRef<OsStr>,
    args: &[S],
    timeout: Duration,
    cap: usize,
) -> Result<Output, ExecError> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let mut child = command.spawn().map_err(|_| ExecError::Spawn)?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(ExecError::Aborted);
    };
    // Dropping this future on timeout kills the child (kill_on_drop).
    let work = async {
        let (out, err) = tokio::join!(read_capped(stdout, cap), read_capped(stderr, cap));
        let (out, err) = (out?, err?);
        let status = child.wait().await.map_err(|_| ExecError::Aborted)?;
        Ok::<_, ExecError>((status, out, err))
    };
    let (status, out, err) = tokio::time::timeout(timeout, work)
        .await
        .map_err(|_| ExecError::Timeout)??;
    Ok(Output {
        code: status.code().ok_or(ExecError::Aborted)?,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
    })
}
