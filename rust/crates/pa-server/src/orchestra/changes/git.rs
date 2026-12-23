//! Running git for reading: argv only, no shell, no window, bounded in time and output.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT: u64 = 2 * 1024 * 1024;
/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const FAILED: &str = "Không đọc được thay đổi bằng git";

/// What git printed, cut at [`MAX_OUTPUT`].
pub(in crate::orchestra) struct Output {
    pub(in crate::orchestra) text: String,
    /// There was more.
    pub(in crate::orchestra) cut: bool,
}

/// `git -C dir args…`. Exit 1 counts as success: `diff --no-index` says "differs" with it.
pub(in crate::orchestra) async fn run(dir: &Path, args: &[&str]) -> Result<Output, String> {
    let mut command = Command::new("git");
    command
        // Reading must not take locks a running job needs, nor start anything the repository's
        // settings name.
        .args(["--no-optional-locks", "--literal-pathspecs"])
        .args(["-c", "core.quotePath=false", "-c", "core.fsmonitor=false"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let read = async {
        let mut child = command.spawn().ok()?;
        let mut bytes = Vec::new();
        let out = child.stdout.take()?;
        out.take(MAX_OUTPUT + 1)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        // The pipe is closed now, so one with more to say ends too.
        let status = child.wait().await.ok()?;
        let cut = bytes.len() as u64 > MAX_OUTPUT;
        (cut || matches!(status.code(), Some(0 | 1))).then_some((bytes, cut))
    };
    let read = tokio::time::timeout(TIMEOUT, read).await.ok().flatten();
    let (bytes, cut) = read.ok_or(FAILED)?;
    Ok(Output {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        cut,
    })
}
