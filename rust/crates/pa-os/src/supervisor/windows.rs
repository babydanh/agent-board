//! Win32 side of the supervisor: identity read on an open process handle (so a
//! PID cannot be recycled between the check and the act), the process table
//! from a Toolhelp snapshot, and one kill-on-close Job Object per tree.
//!
//! The job is this module's own rather than [`crate::job::KillOnCloseJob`]: the
//! supervisor also needs to terminate it on demand, disarm it (release must
//! not kill), and assign the very handle whose identity it just checked.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;

use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, FILETIME, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess, WaitForSingleObject,
};

use super::os::{
    Containment, ParentLink, ProbeResult, ProcessIdentity, Signal, SignalTarget, StartTimeSource,
    basename, same_start_time,
};

/// 100 ns intervals between 1601-01-01 (FILETIME) and 1970-01-01.
const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
/// Exit code of a process the supervisor terminates.
const KILLED_EXIT_CODE: u32 = 1;

#[expect(unsafe_code, reason = "Win32 OpenProcess")]
fn open(pid: u32, access: u32) -> io::Result<OwnedHandle> {
    // SAFETY: OpenProcess has no pointer arguments; null means failure.
    let raw = unsafe { OpenProcess(access, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

#[expect(unsafe_code, reason = "Win32 GetProcessTimes")]
fn creation_time_ms(process: &OwnedHandle) -> io::Result<u64> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let [mut creation, mut exit, mut kernel, mut user] = [zero; 4];
    // SAFETY: the handle is valid and the four out-pointers are live locals.
    let ok = unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let ticks = (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
    ticks
        .checked_sub(UNIX_EPOCH_AS_FILETIME)
        .map(|since_epoch| since_epoch / 10_000)
        .ok_or_else(|| io::Error::other("process creation time precedes 1970"))
}

#[expect(unsafe_code, reason = "Win32 QueryFullProcessImageNameW")]
fn image_name(process: &OwnedHandle) -> io::Result<String> {
    let mut buffer = vec![0_u16; 32_768];
    let mut size = u32::try_from(buffer.len()).map_err(io::Error::other)?;
    // SAFETY: `buffer` holds `size` writable u16s; the call writes at most that many and updates `size`.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &raw mut size,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(usize::try_from(size).map_err(io::Error::other)?);
    let path = OsString::from_wide(&buffer).to_string_lossy().into_owned();
    Ok(basename(&path).to_owned())
}

/// An open handle keeps an exited process object around; it is still dead.
#[expect(unsafe_code, reason = "Win32 WaitForSingleObject")]
fn has_exited(process: &OwnedHandle) -> bool {
    // SAFETY: the handle is valid and was opened with SYNCHRONIZE; a zero timeout never blocks.
    unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_OBJECT_0 }
}

/// Opens `pid` and checks, on that handle, that it still has `start_time_ms`.
fn open_verified(pid: u32, access: u32, start_time_ms: u64) -> io::Result<OwnedHandle> {
    let process = open(pid, access | PROCESS_QUERY_LIMITED_INFORMATION)?;
    if !same_start_time(
        start_time_ms,
        creation_time_ms(&process)?,
        StartTimeSource::FileTime,
    ) {
        return Err(io::Error::other(format!(
            "PID {pid} now belongs to another process"
        )));
    }
    Ok(process)
}

pub(super) fn probe(pid: u32) -> ProbeResult {
    let process = match open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) {
        Ok(process) => process,
        // An unused PID is rejected as an invalid parameter: no such process.
        Err(error)
            if error
                .raw_os_error()
                .and_then(|code| u32::try_from(code).ok())
                == Some(ERROR_INVALID_PARAMETER) =>
        {
            return ProbeResult::Absent;
        }
        Err(error) => return ProbeResult::Unknown(format!("cannot open PID {pid}: {error}")),
    };
    if has_exited(&process) {
        return ProbeResult::Absent;
    }
    match image_name(&process) {
        Ok(image_name) => ProbeResult::Running(ProcessIdentity {
            pid,
            image_name,
            image_name_truncated: false,
            // An unreadable start time stays None, which keeps the verdict at Unproven.
            start_time_ms: creation_time_ms(&process).ok(),
            start_time_source: StartTimeSource::FileTime,
            process_group_id: None,
        }),
        Err(error) => ProbeResult::Unknown(format!("cannot read the image of PID {pid}: {error}")),
    }
}

#[expect(unsafe_code, reason = "Win32 Toolhelp process snapshot")]
pub(super) fn parent_links() -> io::Result<Vec<ParentLink>> {
    // SAFETY: no pointer arguments; INVALID_HANDLE_VALUE means failure.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: an all-zero PROCESSENTRY32W is a valid value; dwSize is set below.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = u32::try_from(size_of::<PROCESSENTRY32W>()).map_err(io::Error::other)?;
    let mut links = Vec::new();
    // SAFETY: the snapshot handle is valid and `entry` is a live, sized struct.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &raw mut entry) };
    while more != 0 {
        links.push(ParentLink {
            pid: entry.th32ProcessID,
            parent_pid: entry.th32ParentProcessID,
        });
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &raw mut entry) };
    }
    Ok(links)
}

/// Windows has no polite signal for a windowless process: both levels kill.
#[expect(unsafe_code, reason = "Win32 TerminateProcess")]
pub(super) fn signal(target: SignalTarget, _signal: Signal) -> io::Result<()> {
    let SignalTarget::Process { pid, start_time_ms } = target else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Windows has no process groups",
        ));
    };
    let process = open_verified(pid, PROCESS_TERMINATE, start_time_ms)?;
    // SAFETY: the handle is valid and was opened with PROCESS_TERMINATE.
    if unsafe { TerminateProcess(process.as_raw_handle(), KILLED_EXIT_CODE) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn contain(pid: u32, start_time_ms: u64) -> io::Result<Option<Box<dyn Containment>>> {
    let process = open_verified(pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE, start_time_ms)?;
    let job = TreeJob::new()?;
    job.assign(&process)?;
    Ok(Some(Box::new(job)))
}

pub(super) fn own_process_group() -> Option<u32> {
    None
}

/// An anonymous Job Object holding one supervised tree; killed on close
/// while armed. Children the root creates after assignment join it.
#[derive(Debug)]
struct TreeJob(OwnedHandle);

impl TreeJob {
    #[expect(unsafe_code, reason = "Win32 job object creation")]
    fn new() -> io::Result<Self> {
        // SAFETY: null attributes and a null name create an anonymous job; null means failure.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        job.set_kill_on_close(true)?;
        Ok(job)
    }

    #[expect(unsafe_code, reason = "Win32 job limits")]
    fn set_kill_on_close(&self, armed: bool) -> io::Result<()> {
        // SAFETY: an all-zero JOBOBJECT_EXTENDED_LIMIT_INFORMATION is a valid "no limits" value.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        if armed {
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(io::Error::other)?;
        // SAFETY: `info` is a valid struct of the class and size passed, alive for the call.
        let ok = unsafe {
            SetInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[expect(unsafe_code, reason = "Win32 job assignment")]
    fn assign(&self, process: &OwnedHandle) -> io::Result<()> {
        // SAFETY: both handles are valid and stay open for the call.
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process.as_raw_handle()) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Containment for TreeJob {
    #[expect(unsafe_code, reason = "Win32 TerminateJobObject")]
    fn terminate(&self) -> io::Result<()> {
        // SAFETY: the job handle is valid for the call.
        if unsafe { TerminateJobObject(self.0.as_raw_handle(), KILLED_EXIT_CODE) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn disarm(&self) -> io::Result<()> {
        self.set_kill_on_close(false)
    }
}
