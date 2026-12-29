//! How busy the processors are, and which programs give way to the user's own.

/// Idle and whole time of all processors since the system started, in one unit; `None` where it is
/// not measured.
#[cfg(windows)]
#[expect(unsafe_code, reason = "GetSystemTimes")]
#[must_use]
pub fn processor_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut idle, mut kernel, mut user) = (zero, zero, zero);
    // SAFETY: three live FILETIMEs to write to.
    let read = unsafe { GetSystemTimes(&raw mut idle, &raw mut kernel, &raw mut user) };
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    // The time in the kernel counts the idle time too.
    (read != 0).then(|| (ticks(idle), ticks(kernel) + ticks(user)))
}

/// Not measured here.
#[cfg(not(windows))]
#[must_use]
pub fn processor_times() -> Option<(u64, u64)> {
    None
}

/// Lets the windows the user works in go before this program and those it starts from now on.
/// Nothing is said when that fails: it then only runs as any other.
#[cfg(windows)]
#[expect(unsafe_code, reason = "OpenProcess and SetPriorityClass")]
pub fn give_way(pid: u32) {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_SET_INFORMATION, SetPriorityClass,
    };

    // SAFETY: no pointer arguments; null means failure.
    let raw = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
    if raw.is_null() {
        return;
    }
    // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: the handle is valid and may set the priority.
    unsafe { SetPriorityClass(process.as_raw_handle(), BELOW_NORMAL_PRIORITY_CLASS) };
}

/// Nothing to do here.
#[cfg(not(windows))]
pub fn give_way(_pid: u32) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_processors_are_measured() {
        let (idle, whole) = processor_times().expect("Windows measures it");
        assert!(0 < idle && idle < whole, "{idle} of {whole}");
    }

    /// TC-LOAD-03: the program gives way, and so does what it starts.
    #[test]
    fn a_program_that_gives_way_starts_others_that_do() {
        use std::io::{BufRead as _, BufReader, Write as _};
        use std::process::{Command, Stdio};

        let mut shell = Command::new(crate::system::system_program("cmd.exe"))
            .arg("/q")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        give_way(shell.id());
        let ask = b"powershell -NoProfile -Command \"'class=' + (Get-Process -Id $PID).PriorityClass\"\r\nexit\r\n";
        shell.stdin.take().unwrap().write_all(ask).unwrap();
        let lines = BufReader::new(shell.stdout.take().unwrap()).lines();
        let said: Vec<String> = lines.map_while(Result::ok).collect();
        shell.wait().unwrap();
        // The shell writes its prompt before it.
        assert!(
            said.iter().any(|line| line.ends_with("class=BelowNormal")),
            "{said:?}"
        );
    }
}
