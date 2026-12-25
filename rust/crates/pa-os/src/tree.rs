//! Starts a process that owns a process tree the service can stop as one (task 3.3, the part of
//! 3.1 deferred here: the root joins its Job Object before it can start a child).
//!
//! Windows: the process is created suspended, assigned to a kill-on-close Job Object and only then
//! resumed, so no child can escape the job; dropping the job kills the tree, and so does the host
//! dying. If the job cannot be made or joined (the host sits in a job that forbids nesting) the tree is
//! stopped with `taskkill /T` as Node does. POSIX: the process leads its own process group, and a
//! stop signals the group with SIGTERM, then the pid itself, as `killClaudeTree` does.
//!
//! A tree dropped while neither stopped nor released (its owner went away mid-run) is stopped too:
//! on Windows the job goes with it; without a job, and on POSIX, it is signalled (POSIX: SIGTERM to
//! the group, SIGKILL after a grace). The programs that signal run on tokio's blocking pool, never
//! on the caller's thread, which may be a route's synchronous part.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
#[cfg(target_os = "linux")]
use std::sync::{LazyLock, mpsc};
use std::time::Duration;

use tokio::process::{Child, Command};

/// How often, and how many times, a released job is checked for being empty before it is kept.
#[cfg(windows)]
const RELEASE_CHECK_EVERY: Duration = Duration::from_millis(50);
#[cfg(windows)]
const RELEASE_CHECKS: u32 = 40;

/// How long a dropped POSIX tree has after SIGTERM before its group gets SIGKILL.
#[cfg(not(windows))]
const DROP_KILL_GRACE: Duration = Duration::from_secs(2);

/// A started process: the tokio child (stdio piped) and the handle that stops its tree.
#[derive(Debug)]
pub struct Spawned {
    /// The root process; its stdin, stdout and stderr are piped.
    pub child: Child,
    /// Stops the root and everything it started.
    pub tree: Tree,
}

/// What stops a process tree. Cheap to clone; all clones act on the same tree.
#[derive(Debug, Clone)]
pub struct Tree(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    pid: u32,
    /// Stopped or released: the tree is no longer this handle's to stop.
    ended: Mutex<bool>,
    /// The job that holds the tree, until a stop or a release.
    #[cfg(windows)]
    job: Mutex<Option<crate::job::KillOnCloseJob>>,
    /// Whether a job held the tree, so a missing one means "already stopped", not "never had one".
    #[cfg(windows)]
    contained: bool,
}

impl Shared {
    /// Marks the tree ended; whether it was still live until now.
    fn end(&self) -> bool {
        !std::mem::replace(&mut *guard(&self.ended), true)
    }
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work` (a program that signals a tree) on tokio's blocking pool inside a runtime, so the
/// caller never waits on it; outside a runtime it runs here.
fn off_thread(work: impl FnOnce() + Send + 'static) {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(work)),
        Err(_) => work(),
    }
}

/// Starts `program` with `args` in `cwd` (no shell) with piped stdio.
///
/// # Errors
/// The spawn error; `NotFound` when the program is not on PATH.
pub fn spawn_tree(program: &OsStr, args: &[String], cwd: &Path) -> io::Result<Spawned> {
    let mut command = Command::new(program);
    command.args(args).current_dir(cwd);
    spawn_command(command)
}

/// As [`spawn_tree`], for a command whose environment the caller changed.
///
/// # Errors
/// The spawn error; `NotFound` when the program is not on PATH.
pub fn spawn_command(mut command: Command) -> io::Result<Spawned> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(false);
    start(&mut command)
}

#[cfg(windows)]
fn start(command: &mut Command) -> io::Result<Spawned> {
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut child = command.spawn()?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("the process ended before it started"))?;
    let job = crate::job::KillOnCloseJob::new()
        .and_then(|job| job.assign_pid(pid).map(|()| job))
        .ok();
    // Resumed whether or not the job took it: a suspended process would hang the run.
    if let Err(error) = resume_main_thread(pid) {
        // Never left suspended, whether or not a job holds it.
        let _ = child.start_kill();
        drop(job);
        return Err(error);
    }
    let contained = job.is_some();
    Ok(Spawned {
        child,
        tree: Tree(Arc::new(Shared {
            pid,
            ended: Mutex::new(false),
            job: Mutex::new(job),
            contained,
        })),
    })
}

#[cfg(not(windows))]
fn start(command: &mut Command) -> io::Result<Spawned> {
    command.process_group(0);
    let child = command.spawn()?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("the process ended before it started"))?;
    Ok(Spawned {
        child,
        tree: Tree(Arc::new(Shared {
            pid,
            ended: Mutex::new(false),
        })),
    })
}

/// As [`spawn_command`], for a child the system must end when this app ends without stopping it
/// (a signal, a crash). Windows needs nothing more: the job goes with the host.
///
/// # Errors
/// The spawn error; `NotFound` when the program is not on PATH.
pub fn spawn_with_app(command: Command) -> io::Result<Spawned> {
    #[cfg(target_os = "linux")]
    return spawn_bound(command);
    #[cfg(not(target_os = "linux"))]
    spawn_command(command)
}

/// Linux sends the signal when the thread that started the child ends, and a runtime's threads come
/// and go: the child is started from one thread that lives as long as the app.
#[cfg(target_os = "linux")]
fn spawn_bound(mut command: Command) -> io::Result<Spawned> {
    type Start = Box<dyn FnOnce() + Send>;
    static LASTING: LazyLock<Option<mpsc::Sender<Start>>> = LazyLock::new(|| {
        let (starts, asked) = mpsc::channel::<Start>();
        let run = move || asked.into_iter().for_each(|start| start());
        let named = std::thread::Builder::new().name("pa-spawn".to_owned());
        named.spawn(run).ok().map(|_| starts)
    });
    let gone = || io::Error::other("nothing can start programs any more");
    let runtime = tokio::runtime::Handle::current();
    let (answer, spawned) = mpsc::sync_channel(1);
    let start: Start = Box::new(move || {
        let _inside = runtime.enter();
        ask_for_signal(&mut command);
        let _ = answer.send(spawn_command(command));
    });
    LASTING
        .as_ref()
        .ok_or_else(gone)?
        .send(start)
        .map_err(|_| gone())?;
    spawned.recv().map_err(|_| gone())?
}

/// SIGTERM, not SIGKILL: the child then stops what it started itself.
#[cfg(target_os = "linux")]
#[expect(unsafe_code, reason = "prctl between fork and exec")]
fn ask_for_signal(command: &mut Command) {
    let app = std::process::id();
    let ask = move || {
        // SAFETY: integer arguments only.
        if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // The app may have ended before the request was made.
        // SAFETY: no arguments.
        if u32::try_from(unsafe { libc::getppid() }).ok() != Some(app) {
            return Err(io::Error::other("the app is gone"));
        }
        Ok(())
    };
    // SAFETY: `ask` only makes system calls that are safe after fork, and allocates nothing
    // unless it fails.
    unsafe { command.pre_exec(ask) };
}

/// Resumes the one thread of a process created suspended.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Win32 thread snapshot and ResumeThread")]
fn resume_main_thread(pid: u32) -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    // SAFETY: no pointer arguments; INVALID_HANDLE_VALUE means failure.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: an all-zero THREADENTRY32 is a valid value; dwSize is set below.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = u32::try_from(size_of::<THREADENTRY32>()).map_err(io::Error::other)?;
    let mut resumed = false;
    // SAFETY: the snapshot handle is valid and `entry` is a live, sized struct.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &raw mut entry) };
    while more != 0 {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: no pointer arguments; null means failure.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                // SAFETY: `thread` is a fresh, valid handle that nothing else owns; dropping closes it.
                let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
                // SAFETY: the handle is valid and was opened with THREAD_SUSPEND_RESUME.
                resumed |= unsafe { ResumeThread(thread.as_raw_handle()) } != u32::MAX;
            }
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &raw mut entry) };
    }
    if resumed {
        Ok(())
    } else {
        Err(io::Error::other("could not resume the new process"))
    }
}

impl Tree {
    /// Stops the root process and everything it started. Stopping twice, or after a release, does nothing.
    pub fn kill(&self) {
        self.0.kill();
    }

    /// The process ended on its own: its children are left running, as Node leaves them. On
    /// Windows a job that still holds a process is kept open for the host's lifetime (so the host
    /// dying still stops them), because dropping it would kill them; an empty one is closed.
    pub fn release(&self) {
        self.0.release();
    }
}

#[cfg(windows)]
impl Shared {
    fn kill(&self) {
        let live = self.end();
        let job = guard(&self.job).take();
        match job {
            Some(job) => drop(job),
            None if live && !self.contained => {
                let pid = self.pid;
                off_thread(move || taskkill(pid));
            }
            None => {}
        }
    }

    fn release(&self) {
        self.end();
        let Some(job) = guard(&self.job).take() else {
            return;
        };
        // The console host Windows gives the root (CREATE_NO_WINDOW) sits in the job for a moment
        // after the root ended, so the job is watched off this thread for a short while.
        off_thread(move || close_once_empty(job));
    }
}

/// Closes `job` once it holds no process, which kills nobody: nothing is left in it to start a
/// process into it. A job still holding one after the wait (a child that outlived the root) is
/// leaked on purpose, one kernel handle per such run; see `Tree::release`.
#[cfg(windows)]
fn close_once_empty(job: crate::job::KillOnCloseJob) {
    for _ in 0..RELEASE_CHECKS {
        if job.active_processes().is_ok_and(|count| count == 0) {
            drop(job);
            return;
        }
        std::thread::sleep(RELEASE_CHECK_EVERY);
    }
    std::mem::forget(job);
}

/// A job still held is dropped with the tree and kills it; a tree that never had one is stopped here.
#[cfg(windows)]
impl Drop for Shared {
    fn drop(&mut self) {
        if self.end() && !self.contained {
            let pid = self.pid;
            off_thread(move || taskkill(pid));
        }
    }
}

/// `taskkill /PID <pid> /T /F` by its system path, output ignored.
#[cfg(windows)]
fn taskkill(pid: u32) {
    let program = crate::system::system_program("taskkill.exe");
    let _ = std::process::Command::new(program)
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(windows))]
impl Shared {
    fn kill(&self) {
        if self.end() {
            let pid = self.pid;
            off_thread(move || terminate(pid));
        }
    }

    fn release(&self) {
        self.end();
    }
}

/// Nobody stopped or released the tree: its owner went away mid-run, so nothing else will.
#[cfg(not(windows))]
impl Drop for Shared {
    fn drop(&mut self) {
        if self.end() {
            let pid = self.pid;
            off_thread(move || {
                terminate(pid);
                std::thread::sleep(DROP_KILL_GRACE);
                signal(&["-KILL", "--", &format!("-{pid}")]);
            });
        }
    }
}

/// SIGTERM to the group the process leads; to the pid itself when the group is gone.
#[cfg(not(windows))]
fn terminate(pid: u32) {
    let pid = pid.to_string();
    if !signal(&["-TERM", "--", &format!("-{pid}")]) {
        signal(&["-TERM", &pid]);
    }
}

/// Runs the `kill` program with `args`; whether it succeeded.
#[cfg(not(windows))]
fn signal(args: &[&str]) -> bool {
    std::process::Command::new(crate::system::system_program("kill"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
