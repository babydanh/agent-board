//! Runs the Node board as a supervised child: Job Object on Windows, restart
//! with backoff after a crash, Ctrl+C / SIGTERM forwarding, and every output
//! line copied to the host's own stdout/stderr and to `board.log` (with the
//! token redacted). Each spawn is a new generation (`PIXEL_AGENTS_RPC_GENERATION`);
//! whenever a child has ended the host runs the slices' generation-closed
//! hooks before it spawns again or returns.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::future::Future;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use pa_services::slices::{CLOSE_WAIT, GENERATION_CLOSE, SliceHooks};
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
/// Slack on top of two folder closes: the terminal kill backstop before them
/// (`TERMINAL_KILL_GRACE_MS + TERMINAL_SHUTDOWN_SLACK_MS` = 3 s) plus RPC slack.
const SHUTDOWN_MARGIN: Duration = Duration::from_secs(5);
/// Time Node gets to shut down after a forwarded signal: a folder disposes
/// its squad, then its work items, each waiting at most `CLOSE_WAIT`.
const SHUTDOWN_GRACE: Duration =
    Duration::from_secs(2 * CLOSE_WAIT.as_secs() + SHUTDOWN_MARGIN.as_secs());
/// Exit code of a board that refused its configuration (e.g. a token list
/// `checkRustSlices` rejects); restarting would only crash-loop.
const CONFIG_EXIT: i32 = 78;
/// Output a pump may still flush after the child exited.
const DRAIN_GRACE: Duration = Duration::from_secs(1);
/// `board.log` permissions on unix: owner read/write only.
#[cfg(unix)]
const LOG_MODE: u32 = 0o600;
/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// RPC variables the host owns; inherited copies are never passed on.
const RPC_ENV: [&str; 4] = [
    "PIXEL_AGENTS_RPC",
    "PIXEL_AGENTS_RPC_SECRET",
    "PIXEL_AGENTS_RPC_HOST_PID",
    GENERATION_ENV,
];
/// The generation of this spawn; Node sends it in its RPC hello.
const GENERATION_ENV: &str = "PIXEL_AGENTS_RPC_GENERATION";

/// Restart and close timings; tests shorten them.
#[derive(Debug, Clone)]
pub(crate) struct Timing {
    pub(crate) backoff_initial: Duration,
    pub(crate) backoff_max: Duration,
    pub(crate) stable_after: Duration,
    pub(crate) generation_close: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            backoff_initial: BACKOFF_INITIAL,
            backoff_max: BACKOFF_MAX,
            stable_after: STABLE_AFTER,
            generation_close: GENERATION_CLOSE,
        }
    }
}

/// What to run and how. `Debug` shows the RPC variable names, never their values.
pub struct Config {
    /// Node executable.
    pub node: OsString,
    /// `dist/cli.js`.
    pub script: PathBuf,
    pub args: HostArgs,
    /// `PIXEL_AGENTS_RPC*` for the child (endpoint, secret, host pid); `cli.ts` deletes
    /// them from its env at startup so agent children never inherit them.
    pub rpc_env: Vec<(&'static str, String)>,
    /// `board.log`; `None` disables the copy.
    pub log: Option<PathBuf>,
    /// Windows: start Node without a console window (the desktop app has none
    /// to share). Ctrl+C then no longer reaches Node through the console.
    pub hide_console: bool,
    /// Run with a generation whenever that Node child has ended.
    pub hooks: Arc<SliceHooks>,
    pub(crate) timing: Timing,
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
            .field("hooks", &self.hooks)
            .field("timing", &self.timing)
            .finish()
    }
}

/// Runs the board until it exits for good; returns the exit code for the host.
pub async fn supervise(config: Config) -> io::Result<i32> {
    supervise_until(config, shutdown_signal()).await
}

/// [`supervise`] that stops on `shutdown` instead of the process signals.
/// Every path where a child ended awaits that generation's close first.
pub(crate) async fn supervise_until(
    config: Config,
    shutdown: impl Future<Output = Signal>,
) -> io::Result<i32> {
    #[cfg(windows)]
    let job = pa_os::job::KillOnCloseJob::new()?;
    let log = config.log.as_deref().and_then(BoardLog::open);
    let mut shutdown = std::pin::pin!(shutdown);
    let mut delay = config.timing.backoff_initial;
    let mut failed_starts = 0;
    let mut generation = 0_u64;
    loop {
        generation += 1;
        let first = generation == 1;
        let argv = if first {
            config.args.first_spawn().to_vec()
        } else {
            config.args.restart()
        };
        let mut child = spawn(&config, &argv, generation)?;
        #[cfg(windows)]
        if let Some(pid) = child.id()
            && let Err(error) = contain(&mut child, job.assign_pid(pid)).await
        {
            note(log.as_ref(), &error.to_string());
            close_generation(&config, generation, log.as_ref()).await;
            return Err(error);
        }
        let ready = Arc::new(AtomicBool::new(false));
        let pumps = start_pumps(&mut child, &ready, log.as_ref());
        let started = Instant::now();
        let status = tokio::select! {
            status = child.wait() => status,
            signal = &mut shutdown => {
                let code = stop(child, signal).await;
                drain(pumps).await;
                close_generation(&config, generation, log.as_ref()).await;
                return code;
            }
        };
        drain(pumps).await;
        // Before any decision and before the backoff sleep: the old
        // generation's runs, PTYs and folders are closed first.
        close_generation(&config, generation, log.as_ref()).await;
        let code = status?.code().unwrap_or(1);
        let was_ready = ready.load(Ordering::Relaxed);
        if code == CONFIG_EXIT {
            note(
                log.as_ref(),
                &format!("board refused its configuration (exit {CONFIG_EXIT}); not restarting"),
            );
            return Ok(code);
        }
        if code == 0 || (first && !was_ready) {
            return Ok(code);
        }
        failed_starts = if was_ready { 0 } else { failed_starts + 1 };
        if failed_starts >= MAX_FAILED_STARTS {
            note(
                log.as_ref(),
                &format!("board failed to start {failed_starts} times; giving up"),
            );
            return Ok(code);
        }
        if started.elapsed() >= config.timing.stable_after {
            delay = config.timing.backoff_initial;
        }
        note(
            log.as_ref(),
            &format!("board exited with code {code}; restarting in {delay:?}"),
        );
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            _ = &mut shutdown => return Ok(0),
        }
        delay = (delay * 2).min(config.timing.backoff_max);
    }
}

/// Runs the slices' hooks for `generation`, at most `generation_close`;
/// past it, logs the modules still closing and goes on (each folder's lock
/// file keeps its single writer, not this wait).
async fn close_generation(config: &Config, generation: u64, log: Option<&BoardLog>) {
    let limit = config.timing.generation_close;
    let close = config.hooks.close_generation(generation);
    if tokio::time::timeout(limit, close).await.is_err() {
        note(
            log,
            &format!(
                "generation {generation} still closing after {limit:?}: {}",
                config.hooks.running().join(", ")
            ),
        );
    }
}

fn spawn(config: &Config, argv: &[OsString], generation: u64) -> io::Result<Child> {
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
    command.env(GENERATION_ENV, generation.to_string());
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
pub(crate) enum Signal {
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

    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use pa_services::slices::{CLOSE_WAIT, SliceHandles, SliceHooks};

    use super::{
        Config, SHUTDOWN_GRACE, SHUTDOWN_MARGIN, Signal, Timing, contain, redact_token,
        supervise_until,
    };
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
            hooks: Arc::new(SliceHooks::none()),
            timing: Timing::default(),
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

    /// A temp dir with a fake board: `behaviour` is JS run with `n` (the
    /// start index), `ready()`, `record(text)` and `dir` in scope.
    struct Board {
        dir: PathBuf,
        script: PathBuf,
    }

    impl Board {
        fn new(tag: &str, behaviour: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "pa-supervise-{tag}-{}-{}",
                std::process::id(),
                Instant::now().elapsed().as_nanos()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let script = dir.join("board.js");
            let prelude = r"
const fs = require('fs');
const path = require('path');
const dir = process.argv[1] ? path.dirname(process.argv[1]) : '.';
const record = (text) => fs.appendFileSync(path.join(dir, 'events.log'), text + '\n');
const n = fs.readdirSync(dir).filter((f) => f.startsWith('start-')).length;
fs.writeFileSync(path.join(dir, 'start-' + n), '');
record('start ' + n);
const ready = () => console.log('Pixel Agents server running at http://127.0.0.1:1/');
";
            std::fs::write(&script, format!("{prelude}\n{behaviour}\n")).unwrap();
            Self { dir, script }
        }

        fn events(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.join("events.log"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        fn config(&self, hooks: SliceHooks, timing: Timing) -> Config {
            Config {
                node: "node".into(),
                script: self.script.clone(),
                args: HostArgs::parse(Vec::new()),
                rpc_env: Vec::new(),
                log: Some(self.dir.join("board.log")),
                hide_console: false,
                hooks: Arc::new(hooks),
                timing,
            }
        }

        fn log(&self) -> String {
            std::fs::read_to_string(self.dir.join("board.log")).unwrap_or_default()
        }
    }

    impl Drop for Board {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Hooks that append `close <generation>` to the board's events after `delay`.
    fn recording_hooks(board: &Board, delay: Duration) -> SliceHooks {
        let events = board.dir.join("events.log");
        let mut handles = SliceHandles::default();
        handles.on_generation_closed(Box::new(move |generation| {
            let events = events.clone();
            Box::pin(async move {
                tokio::time::sleep(delay).await;
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(events)
                    .unwrap();
                std::io::Write::write_all(&mut file, format!("close {generation}\n").as_bytes())
                    .unwrap();
            })
        }));
        handles.into_hooks()
    }

    fn fast() -> Timing {
        Timing {
            backoff_initial: Duration::from_millis(10),
            backoff_max: Duration::from_millis(20),
            ..Timing::default()
        }
    }

    async fn run(config: Config) -> i32 {
        supervise_until(config, std::future::pending::<Signal>())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn tc_host_05_exit_0_awaits_the_close_before_returning() {
        let board = Board::new("exit0", "ready(); setTimeout(() => process.exit(0), 100);");
        let hooks = recording_hooks(&board, Duration::from_millis(300));
        let code = run(board.config(hooks, fast())).await;
        assert_eq!(
            (code, board.events()),
            (0, vec!["start 0".to_owned(), "close 1".into()])
        );
    }

    #[tokio::test]
    async fn tc_host_05_exit_78_awaits_the_close_and_is_not_restarted() {
        let board = Board::new(
            "exit78",
            "ready(); setTimeout(() => process.exit(78), 100);",
        );
        let hooks = recording_hooks(&board, Duration::from_millis(300));
        let code = run(board.config(hooks, fast())).await;
        assert_eq!(
            (code, board.events(), board.log().contains("exit 78")),
            (78, vec!["start 0".to_owned(), "close 1".into()], true)
        );
    }

    #[tokio::test]
    async fn tc_host_05_a_first_start_never_ready_awaits_the_close() {
        let board = Board::new("never", "process.exit(3);");
        let hooks = recording_hooks(&board, Duration::from_millis(300));
        let code = run(board.config(hooks, fast())).await;
        assert_eq!(
            (code, board.events()),
            (3, vec!["start 0".to_owned(), "close 1".into()])
        );
    }

    #[tokio::test]
    async fn tc_host_05_give_up_awaits_the_last_close() {
        let board = Board::new(
            "giveup",
            "if (n === 0) ready(); setTimeout(() => process.exit(1), 50);",
        );
        let hooks = recording_hooks(&board, Duration::from_millis(50));
        let code = run(board.config(hooks, fast())).await;
        let events = board.events();
        assert_eq!(
            (code, events.last().cloned(), events.len()),
            (1, Some("close 6".to_owned()), 12)
        );
    }

    #[tokio::test]
    async fn tc_host_05_a_crash_awaits_the_close_before_the_next_spawn() {
        let board = Board::new(
            "crash",
            "ready(); setTimeout(() => process.exit(n === 0 ? 1 : 0), 100);",
        );
        let hooks = recording_hooks(&board, Duration::from_millis(500));
        let code = run(board.config(hooks, fast())).await;
        assert_eq!(
            (code, board.events()),
            (
                0,
                vec![
                    "start 0".to_owned(),
                    "close 1".into(),
                    "start 1".into(),
                    "close 2".into()
                ]
            )
        );
    }

    #[tokio::test]
    async fn tc_host_05_a_shutdown_signal_awaits_the_close() {
        let board = Board::new(
            "signal",
            "ready(); setInterval(() => { if (fs.existsSync(path.join(dir, 'stop'))) process.exit(0); }, 20);",
        );
        let hooks = recording_hooks(&board, Duration::from_millis(300));
        let config = board.config(hooks, fast());
        let stop_file = board.dir.join("stop");
        let events = board.dir.join("events.log");
        let shutdown = async move {
            while !std::fs::read_to_string(&events).is_ok_and(|t| t.contains("start 0")) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // Unix forwards the signal; elsewhere the fake board watches this file.
            std::fs::write(&stop_file, "").unwrap();
            Signal::Interrupt
        };
        let code = supervise_until(config, shutdown).await.unwrap();
        assert_eq!(
            (code, board.events()),
            (0, vec!["start 0".to_owned(), "close 1".into()])
        );
    }

    #[tokio::test]
    async fn tc_host_05_a_signal_during_the_backoff_returns_after_the_crash_close() {
        let board = Board::new("backoff", "ready(); setTimeout(() => process.exit(1), 50);");
        let hooks = recording_hooks(&board, Duration::from_millis(100));
        let timing = Timing {
            backoff_initial: Duration::from_secs(30),
            ..Timing::default()
        };
        let config = board.config(hooks, timing);
        let events = board.dir.join("events.log");
        let shutdown = async move {
            while !std::fs::read_to_string(&events).is_ok_and(|t| t.contains("close 1")) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Signal::Interrupt
        };
        let started = Instant::now();
        let code = supervise_until(config, shutdown).await.unwrap();
        assert_eq!(
            (
                code,
                board.events(),
                started.elapsed() < Duration::from_secs(10)
            ),
            (0, vec!["start 0".to_owned(), "close 1".into()], true)
        );
    }

    #[tokio::test]
    async fn tc_host_05_a_close_past_its_bound_is_logged_and_the_host_goes_on() {
        // The board notes when it exits: a slow node start on a loaded runner is not the host's
        // wait, only the time from that exit to the return is.
        let board = Board::new(
            "stuck",
            "ready(); setTimeout(() => { record('exit ' + Date.now()); process.exit(0); }, 50);",
        );
        let mut handles = SliceHandles::default();
        handles.on_generation_closed(Box::new(|_| Box::pin(std::future::pending())));
        let timing = Timing {
            generation_close: Duration::from_millis(200),
            ..fast()
        };
        let code = run(board.config(handles.into_hooks(), timing)).await;
        let returned = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        let exited = board
            .events()
            .iter()
            .find_map(|line| line.strip_prefix("exit ")?.parse::<u64>().ok())
            .map(Duration::from_millis)
            .expect("the board noted its exit");
        let log = board.log();
        assert_eq!(
            (
                code,
                returned.saturating_sub(exited) < Duration::from_secs(10),
                log.contains("generation 1 still closing")
            ),
            (0, true, true),
            "{log}"
        );
    }

    #[test]
    fn tc_host_05_shutdown_grace_is_two_close_waits_plus_the_margin() {
        assert_eq!(SHUTDOWN_GRACE, CLOSE_WAIT * 2 + SHUTDOWN_MARGIN);
    }
}
