//! `LocalGuardScanner` (localGuard.ts): runs the git-guard script on this computer every
//! 10 minutes (`--fetch --backup` every 30), and `who.py prune` every 6 hours. One per Node
//! generation: started by it, stopped by it or by its close. Each start restarts the timer with a
//! scan at once (the stub starts it again after every resync, so a reconnect resumes it), except
//! while the same scan is in flight, which goes on; the backup and prune clocks survive a restart.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::AsyncReadExt as _;

const SCAN_INTERVAL: Duration = Duration::from_mins(10);
const BACKUP_INTERVAL: Duration = Duration::from_mins(30);
const PRUNE_INTERVAL: Duration = Duration::from_hours(6);
const MAX_REPORT_BYTES: usize = 2 * 1024 * 1024;
/// Bytes of the script's reason kept for the log.
const MAX_REASON_BYTES: u64 = 500;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one generation's scanner shares with its timer task.
pub(crate) struct Guard {
    /// Where `who.py prune` is looked for (`~/.omp/scripts`).
    home: PathBuf,
    report: Mutex<Option<Value>>,
    timer: Mutex<Option<Timer>>,
    times: Mutex<Times>,
    /// What the timer runs.
    scan: Mutex<Option<Scan>>,
}

/// One start's timer task and whether a scan of that task is in flight now: a flag per start,
/// so an aborted task whose marker drops late never clears the flag of the task after it.
struct Timer {
    task: tokio::task::AbortHandle,
    running: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Default)]
struct Times {
    backup: Option<Instant>,
    prune: Option<Instant>,
}

/// What one scan runs.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Scan {
    pub(crate) node: String,
    pub(crate) script: PathBuf,
    pub(crate) roots: Vec<String>,
}

impl Guard {
    pub(crate) fn new(home: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            home,
            report: Mutex::new(None),
            timer: Mutex::new(None),
            times: Mutex::new(Times::default()),
            scan: Mutex::new(None),
        })
    }

    /// `snapshot`.
    pub(crate) fn snapshot(&self) -> Option<Value> {
        lock(&self.report).clone()
    }

    /// `start`: a scan now, then every 10 minutes; `on_report` hears each good report. A start
    /// while the same scan is in flight leaves it alone (Node skips a tick while one runs, and a
    /// `--fetch --backup` is never killed half-way by a resync); otherwise the timer restarts.
    pub(crate) fn start(
        self: &Arc<Self>,
        scan: Scan,
        on_report: impl Fn(&Value) + Send + Sync + 'static,
    ) {
        let mut timer = lock(&self.timer);
        let in_flight = timer.as_ref().is_some_and(|current| {
            !current.task.is_finished() && current.running.load(Ordering::SeqCst)
        });
        if in_flight && lock(&self.scan).as_ref() == Some(&scan) {
            return;
        }
        *lock(&self.scan) = Some(scan.clone());
        let guard = Arc::clone(self);
        let running = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&running);
        let task = tokio::spawn(async move {
            let mut ticks = tokio::time::interval(SCAN_INTERVAL);
            loop {
                ticks.tick().await;
                // One tick at a time, as Node's `running` flag allows: the loop awaits it.
                if let Err(message) = guard.tick(&scan, &flag, &on_report).await {
                    eprintln!("[Pixel Agents] Local git guard failed: {message}");
                }
            }
        });
        let next = Timer {
            task: task.abort_handle(),
            running,
        };
        if let Some(old) = timer.replace(next) {
            old.task.abort();
        }
    }

    /// `stop`: the timer and any running scan end (its child is killed on drop).
    pub(crate) fn stop(&self) {
        if let Some(timer) = lock(&self.timer).take() {
            timer.task.abort();
        }
    }

    async fn tick(
        &self,
        scan: &Scan,
        running: &Arc<AtomicBool>,
        on_report: &(impl Fn(&Value) + Send + Sync),
    ) -> Result<(), String> {
        // No roots scans nothing: the script itself would fall back to its working directory.
        if scan.roots.is_empty() || !tokio::fs::try_exists(&scan.script).await.unwrap_or(false) {
            return Ok(());
        }
        let _running = Running::set(running);
        let times = *lock(&self.times);
        let backup = times
            .backup
            .is_none_or(|at| at.elapsed() >= BACKUP_INTERVAL);
        let report = run_guard(scan, backup).await?;
        *lock(&self.report) = Some(report.clone());
        on_report(&report);
        if backup {
            lock(&self.times).backup = Some(Instant::now());
        }
        if times.prune.is_none_or(|at| at.elapsed() >= PRUNE_INTERVAL) {
            prune(&self.home).await?;
            lock(&self.times).prune = Some(Instant::now());
        }
        Ok(())
    }
}

/// Marks a scan in flight until dropped (also when its timer task is aborted).
struct Running(Arc<AtomicBool>);

impl Running {
    fn set(flag: &Arc<AtomicBool>) -> Self {
        flag.store(true, Ordering::SeqCst);
        Self(Arc::clone(flag))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The first line of what the script wrote as its reason, without any password of a URL.
async fn first_words(stderr: Option<tokio::process::ChildStderr>) -> String {
    let Some(mut stderr) = stderr else {
        return String::new();
    };
    let mut bytes = Vec::new();
    let _ = (&mut stderr)
        .take(MAX_REASON_BYTES)
        .read_to_end(&mut bytes)
        .await;
    let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
    let text = String::from_utf8_lossy(&bytes);
    let words = text.lines().next().unwrap_or_default().split(' ');
    words.map(without_login).collect::<Vec<_>>().join(" ")
}

/// `scheme://login@host/…` as `scheme://host/…`.
fn without_login(word: &str) -> String {
    match word.split_once("://") {
        Some((scheme, rest)) => {
            let host = rest.split('/').next().unwrap_or(rest);
            let start = host.rfind('@').map_or(0, |at| at + 1);
            format!("{scheme}://{}", &rest[start..])
        }
        None => word.to_owned(),
    }
}

async fn run_guard(scan: &Scan, backup: bool) -> Result<Value, String> {
    let mut command = tokio::process::Command::new(&scan.node);
    command.arg(&scan.script);
    for root in &scan.roots {
        command.args(["--root", root]);
    }
    command.args(["--machine", "local", "--json"]);
    if backup {
        command.args(["--fetch", "--backup"]);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    super::instabox::contain(&child);
    // Drained beside stdout, or a talkative script would fill the pipe and hang.
    let said = tokio::spawn(first_words(child.stderr.take()));
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut bytes = Vec::new();
    let _ = (&mut stdout)
        .take((MAX_REPORT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await;
    if bytes.len() > MAX_REPORT_BYTES {
        let _ = child.start_kill();
        let _ = child.wait().await;
        return Err("Local git-guard report exceeded its size limit.".to_owned());
    }
    let status = child.wait().await.map_err(|error| error.to_string())?;
    if !status.success() {
        let code = status
            .code()
            .map_or_else(|| "null".to_owned(), |code| code.to_string());
        let said = said.await.unwrap_or_default();
        return Err(format!("Local git-guard exited with {code}: {said}"));
    }
    let parsed: Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let valid = parsed.get("machine").and_then(Value::as_str) == Some("local")
        && parsed.get("repos").is_some_and(Value::is_array)
        && parsed.get("risks").is_some_and(Value::is_array);
    if !valid {
        return Err("Local git-guard returned an invalid report.".to_owned());
    }
    Ok(parsed)
}

async fn prune(home: &Path) -> Result<(), String> {
    let script = home.join(".omp").join("scripts").join("who.py");
    if !tokio::fs::try_exists(&script).await.unwrap_or(false) {
        return Ok(());
    }
    // Linux and macOS install no `python`, only `python3`.
    let name = if cfg!(windows) { "python" } else { "python3" };
    let python = std::env::var("PYTHON").unwrap_or_else(|_| name.to_owned());
    let mut command = tokio::process::Command::new(python);
    command
        .arg(&script)
        .args(["prune", "--yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // A stop mid-prune, or a host killed outright, ends it as it ends a scan.
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(super::instabox::CREATE_NO_WINDOW);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    super::instabox::contain(&child);
    let status = child.wait().await.map_err(|error| error.to_string())?;
    if status.success() {
        return Ok(());
    }
    let code = status
        .code()
        .map_or_else(|| "null".to_owned(), |code| code.to_string());
    Err(format!("Local prune process exited with {code}."))
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
