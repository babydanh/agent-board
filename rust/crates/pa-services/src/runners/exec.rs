//! One print-mode process with a prompt, a deadline and bounded output: the leader and judge
//! turns and the auth probe (the shape of `runClaudeTurn` and Node's `execFile` uses).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_domain::company::claude::stream::{TextCapture, Utf8Decoder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;

use super::tree::{Tree, spawn_tree};

/// How long a stopped process is given to be reaped.
const REAP_WAIT: Duration = Duration::from_secs(5);

/// `n` random hex characters for a temporary name (the process id when the OS has no randomness).
pub(super) fn random_name(n: usize) -> String {
    pa_rpc::Secret::generate().map_or_else(
        |_| format!("{:x}", std::process::id()),
        |secret| secret.expose().chars().take(n).collect(),
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What to run.
pub(super) struct Exec {
    pub program: OsString,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Written to stdin, then stdin closes; `None` closes it at once.
    pub stdin: Option<String>,
    pub timeout: Duration,
    pub stdout_cap: usize,
    pub stderr_cap: usize,
}

/// How the process ended. `exit_code` is `None` when it was stopped or never ran.
#[derive(Debug, Default)]
pub(super) struct Done {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub aborted: bool,
    /// Stdout went past its cap and the process was stopped.
    pub overflow: bool,
    pub spawn_error: Option<std::io::Error>,
}

/// The way to stop a running turn from outside (Node's `AbortSignal`).
#[derive(Default)]
pub(super) struct Cancel {
    flag: AtomicBool,
    wake: Notify,
    tree: Mutex<Option<Tree>>,
}

impl Cancel {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Stops the process tree, if one runs, and wakes the reader.
    pub(super) fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        if let Some(tree) = lock(&self.tree).as_ref() {
            tree.kill();
        }
        self.wake.notify_one();
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Runs `spec` to its end; never fails: every way it can go wrong is in `Done`. `on_stdout` hears
/// the decoded stdout as it arrives.
pub(super) async fn exec(
    spec: Exec,
    cancel: &Cancel,
    mut on_stdout: Option<&mut (dyn FnMut(&str) + Send)>,
) -> Done {
    let mut done = Done::default();
    if cancel.is_cancelled() {
        done.aborted = true;
        return done;
    }
    let spawned = match spawn_tree(&spec.program, &spec.args, &spec.cwd) {
        Ok(spawned) => spawned,
        Err(error) => {
            done.spawn_error = Some(error);
            return done;
        }
    };
    let mut child = spawned.child;
    *lock(&cancel.tree) = Some(spawned.tree.clone());
    if cancel.is_cancelled() {
        spawned.tree.kill();
    }
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = spec.stdin.clone();
        tokio::spawn(async move {
            if let Some(prompt) = prompt {
                let _ = stdin.write_all(prompt.as_bytes()).await;
            }
            let _ = stdin.shutdown().await;
        });
    }
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        spawned.tree.kill();
        done.spawn_error = Some(std::io::Error::other("the process has no output pipes"));
        return done;
    };
    let mut out_text = TextCapture::new(spec.stdout_cap);
    let mut err_text = TextCapture::new(spec.stderr_cap);
    let mut decoder = Utf8Decoder::default();
    let (mut out_buf, mut err_buf) = (vec![0_u8; 16 * 1024], vec![0_u8; 8 * 1024]);
    let (mut out_open, mut err_open) = (true, true);
    let timer = tokio::time::sleep(spec.timeout);
    tokio::pin!(timer);
    let mut stopped = false;
    while out_open || err_open {
        tokio::select! {
            read = stdout.read(&mut out_buf), if out_open => match read {
                Ok(count) if count > 0 => {
                    if !out_text.push(&out_buf[..count]) {
                        done.overflow = true;
                        stopped = true;
                        break;
                    }
                    if let Some(listener) = on_stdout.as_mut() {
                        let text = decoder.write(&out_buf[..count]);
                        if !text.is_empty() {
                            listener(&text);
                        }
                    }
                }
                _ => out_open = false,
            },
            read = stderr.read(&mut err_buf), if err_open => match read {
                Ok(count) if count > 0 => {
                    err_text.push(&err_buf[..count]);
                }
                _ => err_open = false,
            },
            () = &mut timer => {
                done.timed_out = true;
                stopped = true;
                break;
            }
            () = cancel.wake.notified() => {
                done.aborted = true;
                stopped = true;
                break;
            }
        }
    }
    if stopped {
        spawned.tree.kill();
    }
    let status = tokio::time::timeout(REAP_WAIT, child.wait()).await;
    if !stopped {
        done.exit_code = status
            .ok()
            .and_then(Result::ok)
            .and_then(|status| status.code());
        spawned.tree.release();
    }
    done.stdout = out_text.text();
    done.stderr = err_text.text();
    done
}
