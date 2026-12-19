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
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};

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
