//! The process host of `company_verify` (`verificationRunner.ts` `runChild`): one approved
//! command, argv-only (no shell), no stdin, both streams drained into bounded captures until the
//! pipes close, killed at its timeout or when its run is aborted.
//!
//! Decisions (differences from Node):
//! - On Windows the child starts suspended, with no console window (Node's `windowsHide`), and
//!   joins a kill-on-close Job Object before it runs; a kill terminates the job, so whatever the
//!   command started dies with it (Node kills the child only). A job that cannot be set up stops
//!   the run before the command executes (a spawn failure, never an uncontained run). The job is
//!   dropped when the run ends, so nothing the command left behind outlives it. Elsewhere only the
//!   child is killed, as Node does.
//! - A child that exited while something it started still holds its pipes is waited for until
//!   the timeout (Node waits for 'close' with no bound once the child itself exited); then the job
//!   is terminated and the run counts as timed out.
//! - After a kill the pipes get [`DRAIN_AFTER_KILL`] to close; readers still blocked then are
//!   left behind (their capture is copied), so a stuck pipe never holds the run.
//! - The environment is this process's without `PIXEL_AGENTS_RPC*` (Node strips them from its own
//!   `process.env` before any child starts).
//! - A killed child reports no exit code and `SIGKILL`, as Node reports a child it killed on
//!   every platform; a child that exited on its own before the kill keeps its code.
//!
//! Scope: per call; nothing outlives [`OsProcess::run`].

use std::ffi::OsString;
use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use pa_domain::company::verification::{
    OutputCapture, ProcessResult, ProcessSpec, VerificationProcess,
};

/// How often the run looks at the child, its pipes, the clock and the abort flag.
const POLL: Duration = Duration::from_millis(10);
/// How long the pipes may stay open after a kill before their readers are left behind.
const DRAIN_AFTER_KILL: Duration = Duration::from_secs(5);
/// The signal Node reports for a child it killed (`child.kill('SIGKILL')`).
const KILLED: &str = "SIGKILL";

/// The verification process host; `cancel` is Node's `AbortSignal`.
pub struct OsProcess {
    cancel: Arc<AtomicBool>,
}

impl OsProcess {
    /// A host whose runs stop once `cancel` is set.
    #[must_use]
    pub fn new(cancel: Arc<AtomicBool>) -> Self {
        Self { cancel }
    }
}

impl VerificationProcess for OsProcess {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn run(&mut self, spec: &ProcessSpec) -> Result<ProcessResult, String> {
        run(spec, &self.cancel)
    }
}

/// The child's environment: `vars` without `PIXEL_AGENTS_RPC*` (case-insensitive, as Windows
/// matches variable names).
pub fn filtered_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
    vars.filter(|(key, _)| {
        !key.to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("PIXEL_AGENTS_RPC")
    })
    .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A started child and what contains it.
struct Started {
    child: Child,
    #[cfg(windows)]
    job: pa_os::job::KillOnCloseJob,
}

impl Started {
    /// Kills the command and, on Windows, everything it started.
    fn kill(&mut self) {
        #[cfg(windows)]
        self.job.terminate();
        #[cfg(not(windows))]
        let _ = self.child.kill();
    }
}

enum StartError {
    /// The OS refused the spawn (Node's asynchronous `error` event).
    Spawn(io::Error),
    /// Nothing ran: an argument the OS cannot take, or no job for the child.
    Refused(String),
}

fn start(spec: &ProcessSpec) -> Result<Started, StartError> {
    let mut command = Command::new(&spec.executable);
    command
        .args(&spec.argv)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(filtered_env(std::env::vars_os()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use pa_os::job::SpawnInJobError;
        match pa_os::job::spawn_in_job(&mut command) {
            Ok((child, job)) => Ok(Started { child, job }),
            Err(SpawnInJobError::Spawn(error)) => Err(spawn_error(error)),
            Err(SpawnInJobError::Contain(error)) => Err(StartError::Refused(format!(
                "the command could not be contained: {error}"
            ))),
        }
    }
    #[cfg(not(windows))]
    {
        command
            .spawn()
            .map(|child| Started { child })
            .map_err(spawn_error)
    }
}

/// A spawn Node would have thrown synchronously (an argument it cannot pass) is refused; the
/// rest arrive as Node's asynchronous `error` event.
fn spawn_error(error: io::Error) -> StartError {
    if error.kind() == io::ErrorKind::InvalidInput {
        StartError::Refused(error.to_string())
    } else {
        StartError::Spawn(error)
    }
}

/// Node's `err.code ?? err.message` for a spawn failure.
fn errno(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "ENOENT".to_owned(),
        io::ErrorKind::PermissionDenied => "EACCES".to_owned(),
        _ => error.to_string(),
    }
}

/// Reads `pipe` to its end into `into`.
fn drain(
    pipe: Option<impl Read + Send + 'static>,
    into: &Arc<Mutex<OutputCapture>>,
) -> io::Result<Option<JoinHandle<()>>> {
    let Some(mut pipe) = pipe else {
        return Ok(None);
    };
    let into = Arc::clone(into);
    let handle = std::thread::Builder::new()
        .name("pa-verify-output".to_owned())
        .spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => lock(&into).push(&buffer[..n]),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        })?;
    Ok(Some(handle))
}

/// Exit code and signal exactly as the OS reported them.
fn outcome(status: ExitStatus) -> (Option<i64>, Option<String>) {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        if let Some(signal) = status.signal() {
            return (None, Some(signal_name(signal)));
        }
        (status.code().map(i64::from), None)
    }
    #[cfg(windows)]
    {
        // Windows exit codes are unsigned (Node reports 3221225477, not -1073741819).
        (
            status
                .code()
                .map(|code| i64::from(u32::from_ne_bytes(code.to_ne_bytes()))),
            None,
        )
    }
}

#[cfg(unix)]
fn signal_name(signal: i32) -> String {
    let name = match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        other => return format!("SIG{other}"),
    };
    name.to_owned()
}

/// Why the child was killed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kill {
    Timeout,
    Abort,
}

/// How the wait ended.
#[derive(Default)]
struct Waited {
    status: Option<ExitStatus>,
    killed: Option<Kill>,
    /// The child had already exited on its own when it was killed.
    exited_before_kill: bool,
}

/// Waits for the child and its pipes, killing it at the deadline or on abort.
fn wait(
    started: &mut Started,
    readers: &[Option<JoinHandle<()>>],
    deadline: Instant,
    cancel: &AtomicBool,
) -> Waited {
    let mut waited = Waited::default();
    let mut exited = false;
    let mut killed_at: Option<Instant> = None;
    loop {
        if !exited {
            match started.child.try_wait() {
                Ok(Some(status)) => (exited, waited.status) = (true, Some(status)),
                Ok(None) => {}
                Err(_) => exited = true,
            }
        }
        let drained = readers
            .iter()
            .all(|reader| reader.as_ref().is_none_or(JoinHandle::is_finished));
        if exited && drained {
            return waited;
        }
        match killed_at {
            Some(at)
                if at.elapsed() >= DRAIN_AFTER_KILL
                    && (exited || at.elapsed() >= DRAIN_AFTER_KILL * 2) =>
            {
                return waited;
            }
            Some(_) => {}
            None => {
                let aborted = cancel.load(Ordering::SeqCst);
                if aborted || Instant::now() >= deadline {
                    waited.killed = Some(if aborted { Kill::Abort } else { Kill::Timeout });
                    waited.exited_before_kill = exited;
                    started.kill();
                    killed_at = Some(Instant::now());
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

fn run(spec: &ProcessSpec, cancel: &AtomicBool) -> Result<ProcessResult, String> {
    let started_at = crate::company::coordinator::now();
    let stdout = Arc::new(Mutex::new(OutputCapture::new(spec.capture_limit)));
    let stderr = Arc::new(Mutex::new(OutputCapture::new(spec.capture_limit)));
    let result = |waited: Waited, spawn_error: Option<String>| {
        let (exit_code, signal) = match waited.status {
            Some(status) if waited.killed.is_none() || waited.exited_before_kill => outcome(status),
            _ if waited.killed.is_some() => (None, Some(KILLED.to_owned())),
            _ => (None, None),
        };
        ProcessResult {
            started_at: started_at.clone(),
            ended_at: crate::company::coordinator::now(),
            exit_code,
            signal,
            spawn_error,
            timed_out: waited.killed == Some(Kill::Timeout),
            aborted: waited.killed == Some(Kill::Abort),
            stdout: lock(&stdout).clone(),
            stderr: lock(&stderr).clone(),
        }
    };
    // An abort that landed during the prerequisite checks starts nothing (the runner looked once,
    // before them).
    if cancel.load(Ordering::SeqCst) {
        let aborted = Waited {
            killed: Some(Kill::Abort),
            ..Waited::default()
        };
        return Ok(result(aborted, None));
    }
    let mut started = match start(spec) {
        Ok(started) => started,
        Err(StartError::Spawn(error)) => return Ok(result(Waited::default(), Some(errno(&error)))),
        Err(StartError::Refused(message)) => return Err(message),
    };
    let readers = match (
        drain(started.child.stdout.take(), &stdout),
        drain(started.child.stderr.take(), &stderr),
    ) {
        (Ok(out), Ok(err)) => [out, err],
        (out, err) => {
            started.kill();
            let _ = started.child.wait();
            let error = out
                .err()
                .or(err.err())
                .map_or_else(String::new, |e| e.to_string());
            return Err(format!("the command's output could not be read: {error}"));
        }
    };
    let deadline = Instant::now() + Duration::from_millis(spec.timeout_ms);
    let waited = wait(&mut started, &readers, deadline, cancel);
    Ok(result(waited, None))
}
