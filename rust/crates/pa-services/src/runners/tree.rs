//! Starts a process that owns a process tree the service can stop as one (task 3.3, the part of
//! 3.1 deferred here: the root joins its Job Object before it can start a child).
//!
//! Windows: the process is created suspended, assigned to a kill-on-close Job Object and only then
//! resumed, so no child can escape the job; dropping the job kills the tree, and so does the host
//! dying. If the job cannot be made or joined (the host sits in a job that forbids nesting) the tree is
//! stopped with `taskkill /T` as Node does. POSIX: the process leads its own process group, and a
//! stop signals the group with SIGTERM, then the pid itself, as `killClaudeTree` does.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::process::{Child, Command};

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
    /// The job that holds the tree, until a stop or a release.
    #[cfg(windows)]
    job: Mutex<Option<pa_os::job::KillOnCloseJob>>,
    /// Whether a job held the tree, so a missing one means "already stopped", not "never had one".
    #[cfg(windows)]
    contained: bool,
    #[cfg(not(windows))]
    stopped: Mutex<bool>,
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts `program` with `args` in `cwd` (no shell) with piped stdio.
///
/// # Errors
/// The spawn error; `NotFound` when the program is not on PATH.
pub fn spawn_tree(program: &OsStr, args: &[String], cwd: &Path) -> io::Result<Spawned> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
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
    let child = command.spawn()?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("the process ended before it started"))?;
    let job = pa_os::job::KillOnCloseJob::new()
        .and_then(|job| job.assign_pid(pid).map(|()| job))
        .ok();
    // Resumed whether or not the job took it: a suspended process would hang the run.
    if let Err(error) = resume_main_thread(pid) {
        if let Some(job) = job {
            drop(job);
        }
        return Err(error);
    }
    let contained = job.is_some();
    Ok(Spawned {
        child,
        tree: Tree(Arc::new(Shared {
            pid,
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
            stopped: Mutex::new(false),
        })),
    })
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
    /// Windows the job is kept open for the host's lifetime (so the host dying still stops them);
    /// it is never dropped here, because dropping it would kill them.
    pub fn release(&self) {
        self.0.release();
    }
}

#[cfg(windows)]
impl Shared {
    fn kill(&self) {
        let job = guard(&self.job).take();
        match job {
            Some(job) => drop(job),
            None if !self.contained => taskkill(self.pid),
            None => {}
        }
    }

    fn release(&self) {
        if let Some(job) = guard(&self.job).take() {
            // Deliberate leak of one kernel handle per released run; see `release`.
            std::mem::forget(job);
        }
    }
}

/// `taskkill /PID <pid> /T /F` by its system path, output ignored.
#[cfg(windows)]
fn taskkill(pid: u32) {
    let program = pa_os::system::system_program("taskkill.exe");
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
        let mut stopped = guard(&self.stopped);
        if *stopped {
            return;
        }
        *stopped = true;
        let pid = self.pid.to_string();
        // The group the process leads first; the pid itself when the group is gone.
        if !signal(&["-TERM", "--", &format!("-{pid}")]) {
            signal(&["-TERM", &pid]);
        }
    }

    fn release(&self) {
        *guard(&self.stopped) = true;
    }
}

/// Runs the `kill` program with `args`; whether it succeeded.
#[cfg(not(windows))]
fn signal(args: &[&str]) -> bool {
    std::process::Command::new(pa_os::system::system_program("kill"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
