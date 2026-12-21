//! Windows Job Object with kill-on-close: every process assigned to it dies
//! when the last handle closes, so a killed host never leaks its board.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};

/// Why [`spawn_in_job`] did not start a contained process.
#[derive(Debug)]
pub enum SpawnInJobError {
    /// The OS refused the spawn itself (nothing started).
    Spawn(io::Error),
    /// The process started but could not be put in its job; it was killed before it ran.
    Contain(io::Error),
}

/// Starts `command` with no console window and suspended, puts it in a fresh
/// [`KillOnCloseJob`] before its first instruction, then resumes it, so nothing it starts can
/// leave the job. Dropping (or terminating) the job kills the whole tree.
///
/// # Errors
/// [`SpawnInJobError::Spawn`] when the spawn fails; [`SpawnInJobError::Contain`] when the job
/// cannot be created or assigned, or the process cannot be resumed (it is killed first).
pub fn spawn_in_job(
    command: &mut std::process::Command,
) -> Result<(std::process::Child, KillOnCloseJob), SpawnInJobError> {
    use std::os::windows::process::CommandExt as _;

    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut child = command.spawn().map_err(SpawnInJobError::Spawn)?;
    let contained = KillOnCloseJob::new()
        .and_then(|job| job.assign_pid(child.id()).map(|()| job))
        .and_then(|job| resume_main_thread(child.id()).map(|()| job));
    match contained {
        Ok(job) => Ok((child, job)),
        Err(error) => {
            // Never left suspended or running outside a job.
            let _ = child.kill();
            let _ = child.wait();
            Err(SpawnInJobError::Contain(error))
        }
    }
}

/// Resumes the one thread of a process created suspended.
#[expect(unsafe_code, reason = "Win32 thread snapshot and ResumeThread")]
fn resume_main_thread(pid: u32) -> io::Result<()> {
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

/// An anonymous job whose processes are killed when it is dropped (or when
/// this process dies and the kernel closes the handle).
#[derive(Debug)]
pub struct KillOnCloseJob(OwnedHandle);

impl KillOnCloseJob {
    /// Creates the job with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    ///
    /// # Errors
    /// When the job cannot be created or configured.
    #[expect(unsafe_code, reason = "Win32 job object creation")]
    pub fn new() -> io::Result<Self> {
        // SAFETY: null attributes and a null name create an anonymous job; null means failure.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        // SAFETY: an all-zero JOBOBJECT_EXTENDED_LIMIT_INFORMATION is a valid "no limits" value.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(io::Error::other)?;
        // SAFETY: `info` is a valid struct of the class and size passed, alive for the call.
        let ok = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Puts the process with this id into the job.
    ///
    /// # Errors
    /// When the process cannot be opened (gone, or not ours) or assigned.
    #[expect(unsafe_code, reason = "Win32 process open and job assignment")]
    pub fn assign_pid(&self, pid: u32) -> io::Result<()> {
        // SAFETY: OpenProcess has no pointer arguments; null means failure.
        let raw = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a fresh, valid handle that nothing else owns; dropping closes it.
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        self.assign(&process)
    }

    /// Puts the process behind `process` (a suspended one, say) into the job.
    ///
    /// # Errors
    /// When the process cannot be assigned.
    #[expect(unsafe_code, reason = "Win32 job assignment")]
    pub fn assign(&self, process: &OwnedHandle) -> io::Result<()> {
        // SAFETY: both handles are valid and stay open for the call.
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process.as_raw_handle()) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// How many processes the job holds now (`ActiveProcesses` of its basic accounting).
    ///
    /// # Errors
    /// When the job cannot be queried.
    #[expect(unsafe_code, reason = "Win32 job accounting query")]
    pub fn active_processes(&self) -> io::Result<u32> {
        // SAFETY: an all-zero JOBOBJECT_BASIC_ACCOUNTING_INFORMATION is a valid value to fill.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let size = u32::try_from(size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>())
            .map_err(io::Error::other)?;
        // SAFETY: `info` is a live struct of the class and size passed; the length pointer may be null.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.ActiveProcesses)
    }

    /// Whether the process with this id runs in the job.
    ///
    /// # Errors
    /// When the process cannot be opened or queried.
    #[expect(unsafe_code, reason = "Win32 process open and job query")]
    pub fn contains(&self, pid: u32) -> io::Result<bool> {
        // SAFETY: OpenProcess has no pointer arguments; null means failure.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a fresh, valid handle that nothing else owns; dropping closes it.
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut inside = 0;
        // SAFETY: both handles are valid for the call; `inside` is a valid out-pointer.
        if unsafe {
            IsProcessInJob(
                process.as_raw_handle(),
                self.0.as_raw_handle(),
                &raw mut inside,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(inside != 0)
    }

    /// Kills every process in the job now (exit code 1); the job stays usable.
    #[expect(unsafe_code, reason = "Win32 job termination")]
    pub fn terminate(&self) {
        // SAFETY: the job handle is valid while `self` lives. A failure leaves the processes
        // to the kill-on-close drop.
        let _ = unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}
