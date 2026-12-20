//! One Claude Code or agy work-item run: the process, its timer and its view (ports of
//! `claudeRuns.ts` and `agyRuns.ts`). The state machine is `pa-domain`'s; this module owns the
//! process, the temporary `--mcp-config` file and the notifications.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_domain::company::agy;
use pa_domain::company::claude;
use pa_domain::company::claude::stream::{LineSplitter, TextCapture};
use pa_rpc::Hub;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::sync::Notify;

use super::RunnersSettings;
use super::machine::{Kind, Machine};
use super::tree::{Tree, spawn_tree};

/// Longest single stream line read, in UTF-16 units; a longer line is dropped whole.
const LINE_MAX_UNITS: usize = 4 * 1024 * 1024;
/// Stderr kept from one Claude Code run; the rest is dropped.
const STDERR_MAX_BYTES: usize = 64 * 1024;
/// How long the reader waits for a stopped process to be reaped.
const REAP_WAIT: Duration = Duration::from_secs(5);
/// Start of every run's config file name, so a stray file is easy to recognise.
const MCP_FILE_PREFIX: &str = "pixel-agents-claude-mcp-";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a run starts: the program, its argv, the folder, the prompt and the config file to write.
pub(super) struct Launch {
    pub program: OsString,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub prompt: String,
    /// The `--mcp-config` file and its JSON (Claude Code runs only).
    pub mcp_file: Option<(PathBuf, String)>,
    pub stdout_cap: Option<usize>,
}

/// Where the views of a run another slice started in process go (work items), instead of Node.
/// Called with the run's lock held: it must only hand the view on, never block.
pub(crate) type ViewSink = Arc<dyn Fn(&Value) + Send + Sync>;

/// One run, shared by the task that reads its process and the calls that stop it.
pub(super) struct RunCell {
    hub: Hub,
    sink: Option<ViewSink>,
    kind: Kind,
    id: String,
    machine: Mutex<Machine>,
    tree: Mutex<Option<Tree>>,
    mcp_file: Mutex<Option<PathBuf>>,
    final_sent: AtomicBool,
    /// Wakes the reader when the run ended outside it (a stop, a timeout, an output overflow).
    ended: Notify,
}

impl RunCell {
    pub(super) fn new(
        hub: Hub,
        kind: Kind,
        id: String,
        machine: Machine,
        sink: Option<ViewSink>,
    ) -> Arc<Self> {
        Arc::new(Self {
            hub,
            sink,
            kind,
            id,
            machine: Mutex::new(machine),
            tree: Mutex::new(None),
            mcp_file: Mutex::new(None),
            final_sent: AtomicBool::new(false),
            ended: Notify::new(),
        })
    }

    pub(super) fn view(&self) -> Value {
        lock(&self.machine).view(&self.id)
    }

    /// Applies `change` to the machine and tells Node: a change as a plain view, the end as the
    /// lossless frame that closes the run's handle (sent once). Sent under the lock, so a stale
    /// view can never follow the final one.
    fn step(&self, change: impl FnOnce(&mut Machine) -> bool) {
        let mut machine = lock(&self.machine);
        let changed = change(&mut machine);
        let view = machine.view(&self.id);
        if machine.is_running() {
            if changed {
                self.tell(&view, false);
            }
            return;
        }
        if self.final_sent.swap(true, Ordering::SeqCst) {
            return;
        }
        self.remove_mcp_file();
        self.tell(&view, true);
        self.ended.notify_one();
    }

    /// Hands a view to the slice that started the run, else to Node (the last one lossless).
    fn tell(&self, view: &Value, last: bool) {
        if let Some(sink) = &self.sink {
            sink(view);
        } else if last {
            // No peer left to tell: the generation hook cleans up what is left.
            let _ = self
                .hub
                .notify_lossless_close(self.kind.view_method(), view);
        } else {
            self.hub.notify(self.kind.view_method(), view);
        }
    }

    fn remove_mcp_file(&self) {
        let Some(path) = lock(&self.mcp_file).take() else {
            return;
        };
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                // The error kind only: never the path or the content.
                self.hub.notify(
                    "runners.log",
                    &serde_json::json!({
                        "level": "warn",
                        "message": format!("could not remove a temporary MCP config file ({:?})", error.kind()),
                    }),
                );
            }
        }
    }

    fn stop_process(&self) {
        if let Some(tree) = lock(&self.tree).as_ref() {
            tree.kill();
        }
    }

    pub(super) fn is_running(&self) -> bool {
        lock(&self.machine).is_running()
    }

    /// Stops the run's process tree and ends it as killed. A run that ended is left as it is.
    pub(super) fn kill(&self) {
        if !self.is_running() {
            return;
        }
        self.stop_process();
        self.step(Machine::on_kill);
    }

    fn timeout(&self) {
        if !self.is_running() {
            return;
        }
        self.stop_process();
        self.step(Machine::on_timeout);
    }

    /// agy only: its stdout went past the cap.
    fn overflow(&self) {
        if !self.is_running() {
            return;
        }
        self.stop_process();
        self.step(|machine| match machine {
            Machine::Agy(run) => run.on_output_overflow(),
            Machine::Claude(_) => false,
        });
    }
}

/// A new path in the OS temp directory for one run's config: the run id with every character outside
/// `[A-Za-z0-9_-]` replaced, and a random part so two runs never share a name.
pub(super) fn mcp_config_path(temp_dir: &std::path::Path, run_id: &str) -> PathBuf {
    let safe: String = run_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let random = super::exec::random_name(32);
    temp_dir.join(format!("{MCP_FILE_PREFIX}{safe}-{random}.json"))
}

/// Creates the config file with the run's JSON: exclusive, and readable by this user only on POSIX.
fn write_mcp_file(path: &std::path::Path, json: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(json.as_bytes())
}

/// After the config file was written: whether the run was stopped meanwhile, in which case the
/// file is removed here by its path, since nothing else removes it now (a stop that came during
/// the write already took the path, found no file yet and removed nothing).
fn stopped_while_writing(cell: &RunCell, path: &std::path::Path) -> bool {
    if cell.is_running() {
        return false;
    }
    lock(&cell.mcp_file).take();
    let _ = std::fs::remove_file(path);
    true
}

/// Runs one run to its end: the config file, the spawn, the reads, the timer and the close.
pub(super) async fn drive(cell: Arc<RunCell>, settings: Arc<RunnersSettings>, launch: Launch) {
    if !cell.is_running() {
        return;
    }
    if let Some((path, json)) = &launch.mcp_file {
        *lock(&cell.mcp_file) = Some(path.clone());
        if write_mcp_file(path, json).is_err() {
            cell.step(|machine| match machine {
                Machine::Claude(run) => run.on_config_file_error(),
                Machine::Agy(_) => false,
            });
            return;
        }
        if stopped_while_writing(&cell, path) {
            return;
        }
    }
    let spawned = match spawn_tree(&launch.program, &launch.args, &launch.cwd) {
        Ok(spawned) => spawned,
        Err(error) => {
            let not_found = error.kind() == std::io::ErrorKind::NotFound;
            cell.step(|machine| machine.on_spawn_error(not_found, &error.to_string()));
            return;
        }
    };
    let mut child = spawned.child;
    *lock(&cell.tree) = Some(spawned.tree.clone());
    if !cell.is_running() {
        // Stopped while the process started: it must not outlive its record.
        spawned.tree.kill();
        let _ = tokio::time::timeout(REAP_WAIT, child.wait()).await;
        return;
    }
    cell.step(|machine| {
        machine.set_pid(child.id());
        true
    });
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = launch.prompt;
        tokio::spawn(async move {
            // A process that exits before reading its prompt breaks the pipe; its close tells.
            let _ = stdin.write_all(prompt.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        cell.stop_process();
        cell.step(|machine| machine.on_spawn_error(false, "the process has no output pipes"));
        return;
    };
    let result = pump(
        &cell,
        settings.run_timeout,
        launch.stdout_cap,
        stdout,
        stderr,
    )
    .await;
    let code = match tokio::time::timeout(REAP_WAIT, child.wait()).await {
        Ok(Ok(status)) => status.code(),
        _ => None,
    };
    if let Some(stderr_text) = result {
        let max = settings.result_max_chars;
        cell.step(|machine| machine.on_close(code, &stderr_text, max));
        spawned.tree.release();
    }
}

/// Reads the process's output until both pipes close, or the run ended outside the reader (the
/// timer, a stop, an overflow). Gives the stderr text once the pipes closed on their own.
async fn pump(
    cell: &Arc<RunCell>,
    timeout: Duration,
    stdout_cap: Option<usize>,
    mut stdout: ChildStdout,
    mut stderr: ChildStderr,
) -> Option<String> {
    let mut lines = LineSplitter::new(LINE_MAX_UNITS);
    let mut errors = TextCapture::new(STDERR_MAX_BYTES);
    let (mut out_buf, mut err_buf) = (vec![0_u8; 16 * 1024], vec![0_u8; 8 * 1024]);
    let (mut out_open, mut err_open) = (true, true);
    let mut seen = 0_usize;
    let timer = tokio::time::sleep(timeout);
    tokio::pin!(timer);
    while out_open || err_open {
        tokio::select! {
            read = stdout.read(&mut out_buf), if out_open => match read {
                Ok(count) if count > 0 => {
                    seen += count;
                    if stdout_cap.is_some_and(|cap| seen > cap) {
                        cell.overflow();
                        return None;
                    }
                    for line in lines.push(&out_buf[..count]) {
                        cell.step(|machine| machine.on_line(&line));
                    }
                }
                _ => out_open = false,
            },
            read = stderr.read(&mut err_buf), if err_open => match read {
                Ok(count) if count > 0 => {
                    errors.push(&err_buf[..count]);
                }
                _ => err_open = false,
            },
            () = &mut timer => {
                cell.timeout();
                return None;
            }
            () = cell.ended.notified() => return None,
        }
    }
    for line in lines.end() {
        cell.step(|machine| machine.on_line(&line));
    }
    Some(errors.text())
}

/// The machine of a new Claude Code run.
pub(super) fn claude_machine(session_id: &str) -> Machine {
    Machine::Claude(claude::run::Run::new(session_id))
}

/// The machine of a new agy run.
pub(super) fn agy_machine(conversation_id: Option<&str>) -> Machine {
    Machine::Agy(agy::run::Run::new(conversation_id))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pa_rpc::Registry;

    use super::{
        Kind, RunCell, claude_machine, lock, mcp_config_path, stopped_while_writing, write_mcp_file,
    };

    #[test]
    fn a_stop_that_came_while_the_config_was_written_should_still_remove_the_file() {
        let dir = std::env::temp_dir().join(format!("pa-runners-race-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = mcp_config_path(&dir, "run-1");
        let cell = RunCell::new(
            Registry::new().hub(),
            Kind::Claude,
            "run-1".to_owned(),
            claude_machine("session-1"),
            None,
        );
        // What drive does before the write; the stop lands before the file exists.
        *lock(&cell.mcp_file) = Some(path.clone());
        cell.kill();
        write_mcp_file(&path, "{}").unwrap();
        let stopped = stopped_while_writing(&cell, &path);
        let left = path.exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((stopped, left), (true, false), "(stopped, file left)");
    }
}
