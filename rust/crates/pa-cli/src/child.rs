//! Runs the Node board as a supervised child: Job Object on Windows, restart
//! with backoff after a crash, Ctrl+C / SIGTERM forwarding, and every output
//! line copied to the host's own stdout/stderr and to `board.log` (with the
//! token redacted).

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

use crate::args::HostArgs;

/// Node prints this once the board listens (the contract harness waits for it too).
const READY_MARK: &str = "Pixel Agents server running at ";
const BACKOFF_INITIAL: Duration = Duration::from_millis(500);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
/// A child that ran this long resets the backoff.
const STABLE_AFTER: Duration = Duration::from_secs(60);
/// Restarts that never reach the ready line before the host gives up.
const MAX_FAILED_STARTS: u32 = 5;
/// Time Node gets to shut down after a forwarded signal.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
/// Output a pump may still flush after the child exited.
const DRAIN_GRACE: Duration = Duration::from_secs(1);
/// `board.log` permissions on unix: owner read/write only.
#[cfg(unix)]
const LOG_MODE: u32 = 0o600;
/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// RPC variables the host owns; inherited copies are never passed on.
const RPC_ENV: [&str; 2] = ["PIXEL_AGENTS_RPC", "PIXEL_AGENTS_RPC_SECRET"];

/// What to run and how. `Debug` shows the RPC variable names, never their values.
pub struct Config {
    /// Node executable.
    pub node: OsString,
    /// `dist/cli.js`.
    pub script: PathBuf,
    pub args: HostArgs,
    /// `PIXEL_AGENTS_RPC*` for the child (endpoint and secret); `cli.ts` deletes
    /// them from its env at startup so agent children never inherit them.
    pub rpc_env: Vec<(&'static str, String)>,
    /// `board.log`; `None` disables the copy.
    pub log: Option<PathBuf>,
    /// Windows: start Node without a console window (the desktop app has none
    /// to share). Ctrl+C then no longer reaches Node through the console.
    pub hide_console: bool,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let rpc_env: Vec<_> = self.rpc_env.iter().map(|(key, _)| *key).collect();
        f.debug_struct("Config")
            .field("node", &self.node)
            .field("script", &self.script)
            .field("args", &self.args)
            .field("rpc_env", &rpc_env)
            .field("log", &self.log)
            .field("hide_console", &self.hide_console)
            .finish()
    }
}

/// Runs the board until it exits for good; returns the exit code for the host.
pub async fn supervise(config: Config) -> io::Result<i32> {
    #[cfg(windows)]
    let job = pa_os::job::KillOnCloseJob::new()?;
    let log = config.log.as_deref().and_then(BoardLog::open);
    let mut shutdown = Box::pin(shutdown_signal());
    let mut delay = BACKOFF_INITIAL;
    let mut failed_starts = 0;
    let mut first = true;
    loop {
        let argv = if first {
            config.args.first_spawn().to_vec()
        } else {
            config.args.restart()
        };
        let mut child = spawn(&config, &argv)?;
        #[cfg(windows)]
        if let Some(pid) = child.id() {
            contain(&mut child, job.assign_pid(pid))
                .await
                .inspect_err(|error| note(log.as_ref(), &error.to_string()))?;
        }
        let ready = Arc::new(AtomicBool::new(false));
        let pumps = start_pumps(&mut child, &ready, log.as_ref());
        let started = Instant::now();
        let status = tokio::select! {
            status = child.wait() => status?,
            signal = &mut shutdown => return stop(child, signal).await,
        };
        drain(pumps).await;
        let code = status.code().unwrap_or(1);
        let was_ready = ready.load(Ordering::Relaxed);
        if code == 0 || (first && !was_ready) {
            return Ok(code);
        }
        first = false;
        failed_starts = if was_ready { 0 } else { failed_starts + 1 };
        if failed_starts >= MAX_FAILED_STARTS {
            note(
                log.as_ref(),
                &format!("board failed to start {failed_starts} times; giving up"),
            );
            return Ok(code);
        }
        if started.elapsed() >= STABLE_AFTER {
            delay = BACKOFF_INITIAL;
        }
        note(
            log.as_ref(),
            &format!("board exited with code {code}; restarting in {delay:?}"),
        );
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            _ = &mut shutdown => return Ok(0),
        }
        delay = (delay * 2).min(BACKOFF_MAX);
    }
}

fn spawn(config: &Config, argv: &[OsString]) -> io::Result<Child> {
    let mut command = Command::new(&config.node);
    command
        .arg(&config.script)
        .args(argv)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    if config.hide_console {
        command.creation_flags(CREATE_NO_WINDOW);
    }
    for key in RPC_ENV {
        command.env_remove(key);
    }
    for (key, value) in &config.rpc_env {
        command.env(key, value);
    }
    command.spawn()
}

/// A board outside the Job Object would outlive a killed host and leak its
/// agents: kill it and fail instead of running it uncontained.
#[cfg(any(windows, test))]
async fn contain(child: &mut Child, assigned: io::Result<()>) -> io::Result<()> {
    let Err(error) = assigned else {
        return Ok(());
    };
    // The child may already be gone; the error below is what matters.
    let _ = child.kill().await;
    Err(io::Error::new(
        error.kind(),
        format!("could not put the board in a job object: {error}"),
    ))
}

/// Which signal ended the host.
#[derive(Debug, Clone, Copy)]
enum Signal {
    Interrupt,
    #[cfg_attr(windows, expect(dead_code, reason = "SIGTERM exists on unix only"))]
    Terminate,
}

async fn shutdown_signal() -> Signal {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let Ok(mut terminate) = signal(SignalKind::terminate()) else {
            return interrupt().await;
        };
        tokio::select! {
            signal = interrupt() => signal,
            _ = terminate.recv() => Signal::Terminate,
        }
    }
    #[cfg(not(unix))]
    interrupt().await
}

async fn interrupt() -> Signal {
    if tokio::signal::ctrl_c().await.is_err() {
        // No handler could be installed: never resolve rather than stop at once.
        std::future::pending::<()>().await;
    }
    Signal::Interrupt
}

/// Lets Node shut down on the forwarded signal, then kills it if it hangs.
async fn stop(mut child: Child, signal: Signal) -> io::Result<i32> {
    forward(&child, signal);
    if let Ok(status) = tokio::time::timeout(SHUTDOWN_GRACE, child.wait()).await {
        return Ok(status?.code().unwrap_or(0));
    }
    child.kill().await?;
    Ok(1)
}

/// Unix: send the same signal to Node (it may not share our process group).
/// Windows: Node shares the console and already received the same Ctrl+C.
fn forward(child: &Child, signal: Signal) {
    #[cfg(unix)]
    if let Some(pid) = child.id().and_then(|pid| libc::pid_t::try_from(pid).ok()) {
        let signal = match signal {
            Signal::Interrupt => libc::SIGINT,
            Signal::Terminate => libc::SIGTERM,
        };
        // A failure (already gone) leaves the grace timeout to kill it.
        #[expect(unsafe_code, reason = "kill(2) on our own child's pid")]
        // SAFETY: kill only sends a signal; pid is our live child, never 0 or -1.
        let _ = unsafe { libc::kill(pid, signal) };
    }
    #[cfg(not(unix))]
    let _ = (child, signal);
}

fn start_pumps(
    child: &mut Child,
    ready: &Arc<AtomicBool>,
    log: Option<&BoardLog>,
) -> Vec<JoinHandle<()>> {
    let mut pumps = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        pumps.push(pump(
            stdout,
            tokio::io::stdout(),
            log.cloned(),
            Some(Arc::clone(ready)),
        ));
    }
    if let Some(stderr) = child.stderr.take() {
        pumps.push(pump(stderr, tokio::io::stderr(), log.cloned(), None));
    }
    pumps
}

/// Copies child output line by line to `sink` and the log; flags the ready line.
fn pump<R, W>(
    source: R,
    mut sink: W,
    log: Option<BoardLog>,
    ready: Option<Arc<AtomicBool>>,
) -> JoinHandle<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut reader = BufReader::new(source);
        let mut line = Vec::new();
        while matches!(reader.read_until(b'\n', &mut line).await, Ok(n) if n > 0) {
            // The host's own stdout may be closed; the log copy still matters.
            let _ = sink.write_all(&line).await;
            let _ = sink.flush().await;
            let text = String::from_utf8_lossy(&line);
            if let Some(ready) = &ready
                && text.contains(READY_MARK)
            {
                ready.store(true, Ordering::Relaxed);
            }
            if let Some(log) = &log {
                log.append(&redact_token(&text));
            }
            line.clear();
        }
    })
}

/// Waits briefly for the pumps; a grandchild holding the pipe must not block a restart.
async fn drain(pumps: Vec<JoinHandle<()>>) {
    for pump in pumps {
        let abort = pump.abort_handle();
        if tokio::time::timeout(DRAIN_GRACE, pump).await.is_err() {
            abort.abort();
        }
    }
}

/// Replaces every `token=<value>` with `token=<redacted>`.
pub fn redact_token(text: &str) -> String {
    const KEY: &str = "token=";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(KEY) {
        let (before, after) = rest.split_at(at + KEY.len());
        out.push_str(before);
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '&' | '"' | '\'' | '<' | '>'))
            .unwrap_or(after.len());
        if end > 0 {
            out.push_str("<redacted>");
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Append-only `board.log`, shared by the stdout and stderr pumps.
#[derive(Debug, Clone)]
struct BoardLog(Arc<Mutex<File>>);

impl BoardLog {
    /// Opens (creating) the log; a failure only disables the copy.
    fn open(path: &Path) -> Option<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        // Output lines may carry paths and names; only the user may read them.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, LOG_MODE);
        match options.open(path) {
            Ok(file) => Some(Self(Arc::new(Mutex::new(file)))),
            Err(error) => {
                eprintln!(
                    "[Pixel Agents] board log {} unavailable: {error}",
                    path.display()
                );
                None
            }
        }
    }

    fn append(&self, text: &str) {
        let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = file.write_all(text.as_bytes());
    }
}

/// A host message on stderr and in the log.
fn note(log: Option<&BoardLog>, message: &str) {
    let line = format!("[Pixel Agents] host: {message}\n");
    eprint!("{line}");
    if let Some(log) = log {
        log.append(&line);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tokio::process::Command;

    use super::{Config, contain, redact_token};
    use crate::args::HostArgs;

    #[test]
    fn config_debug_never_shows_the_rpc_secret() {
        let config = Config {
            node: "node".into(),
            script: PathBuf::from("cli.js"),
            args: HostArgs::parse(Vec::new()),
            rpc_env: vec![("PIXEL_AGENTS_RPC_SECRET", "topsecret-value".to_owned())],
            log: None,
            hide_console: false,
        };
        assert!(!format!("{config:?}").contains("topsecret-value"));
    }

    #[tokio::test]
    async fn a_board_the_job_object_refused_is_killed_and_reported() {
        let mut child = Command::new("node")
            .args(["-e", "setInterval(() => {}, 1000)"])
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let result = contain(&mut child, Err(std::io::Error::other("access denied"))).await;
        assert_eq!(
            (result.is_err(), child.try_wait().unwrap().is_some()),
            (true, true)
        );
    }

    #[cfg(unix)]
    #[test]
    fn board_log_is_created_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pa-board-log-{}", std::process::id()));
        let path = dir.join("board.log");
        let log = super::BoardLog::open(&path);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn redacts_the_token_in_a_start_url() {
        assert_eq!(
            redact_token("at http://127.0.0.1:3197/?token=abc123&x=1\n"),
            "at http://127.0.0.1:3197/?token=<redacted>&x=1\n"
        );
    }

    #[test]
    fn leaves_text_without_a_token_alone() {
        assert_eq!(redact_token("token= nothing"), "token= nothing");
    }
}
