//! `LocalGuardScanner` (localGuard.ts): runs the git-guard script on this computer every
//! 10 minutes (`--fetch --backup` every 30), and `who.py prune` every 6 hours. One per Node
//! generation: started by it, stopped by it or by its close. Each start restarts the timer with a
//! scan at once (the stub starts it again after every resync, so a reconnect resumes it); the
//! backup and prune clocks survive a restart.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::AsyncReadExt as _;

use super::hub::home_dir;

const SCAN_INTERVAL: Duration = Duration::from_mins(10);
const BACKUP_INTERVAL: Duration = Duration::from_mins(30);
const PRUNE_INTERVAL: Duration = Duration::from_hours(6);
const MAX_REPORT_BYTES: usize = 2 * 1024 * 1024;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one generation's scanner shares with its timer task.
pub(crate) struct Guard {
    report: Mutex<Option<Value>>,
    timer: Mutex<Option<tokio::task::AbortHandle>>,
    times: Mutex<Times>,
}

#[derive(Clone, Copy, Default)]
struct Times {
    backup: Option<Instant>,
    prune: Option<Instant>,
}

/// What one scan runs.
pub(crate) struct Scan {
    pub(crate) node: String,
    pub(crate) script: PathBuf,
    pub(crate) roots: Vec<String>,
}

impl Guard {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            report: Mutex::new(None),
            timer: Mutex::new(None),
            times: Mutex::new(Times::default()),
        })
    }

    /// `snapshot`.
    pub(crate) fn snapshot(&self) -> Option<Value> {
        lock(&self.report).clone()
    }

    /// `start`: a scan now, then every 10 minutes; `on_report` hears each good report. A start
    /// while running restarts the timer (and a scan in flight, whose child is killed).
    pub(crate) fn start(
        self: &Arc<Self>,
        scan: Scan,
        on_report: impl Fn(&Value) + Send + Sync + 'static,
    ) {
        let guard = Arc::clone(self);
        let task = tokio::spawn(async move {
            let mut ticks = tokio::time::interval(SCAN_INTERVAL);
            loop {
                ticks.tick().await;
                // One tick at a time, as Node's `running` flag allows: the loop awaits it.
                if let Err(message) = guard.tick(&scan, &on_report).await {
                    eprintln!("[Pixel Agents] Local git guard failed: {message}");
                }
            }
        });
        if let Some(old) = lock(&self.timer).replace(task.abort_handle()) {
            old.abort();
        }
    }

    /// `stop`: the timer and any running scan end (its child is killed on drop).
    pub(crate) fn stop(&self) {
        if let Some(timer) = lock(&self.timer).take() {
            timer.abort();
        }
    }

    async fn tick(
        &self,
        scan: &Scan,
        on_report: &(impl Fn(&Value) + Send + Sync),
    ) -> Result<(), String> {
        if !tokio::fs::try_exists(&scan.script).await.unwrap_or(false) {
            return Ok(());
        }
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
            prune().await?;
            lock(&self.times).prune = Some(Instant::now());
        }
        Ok(())
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop();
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
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    super::instabox::contain(&child);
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
        return Err(format!("Local git-guard exited with {code}."));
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

async fn prune() -> Result<(), String> {
    let script = home_dir().join(".omp").join("scripts").join("who.py");
    if !tokio::fs::try_exists(&script).await.unwrap_or(false) {
        return Ok(());
    }
    let python = std::env::var("PYTHON").unwrap_or_else(|_| "python".to_owned());
    let status = tokio::process::Command::new(python)
        .arg(&script)
        .args(["prune", "--yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|error| error.to_string())?;
    if status.success() {
        return Ok(());
    }
    let code = status
        .code()
        .map_or_else(|| "null".to_owned(), |code| code.to_string());
    Err(format!("Local prune process exited with {code}."))
}
