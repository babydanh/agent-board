//! Who owns a board, asked of the OS rather than of the board itself: the
//! pid that LISTENs on a loopback port and whether it runs as the current
//! user; and stopping a foreign board through a process handle that was
//! checked first (never a kill by pid number).

use std::net::Ipv4Addr;

/// The process that owns the LISTEN socket of a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub pid: u32,
    /// Runs under the same user SID as this app.
    pub current_user: bool,
}

/// What the OS says about a process opened by handle.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessFacts {
    /// Full path of its executable.
    pub image: String,
    pub current_user: bool,
}

/// Executables a board runs as: the Node board or the Rust `pixel-agents`.
#[cfg(any(windows, test))]
const BOARD_IMAGES: [&str; 2] = ["node.exe", "pixel-agents.exe"];

/// Whether the executable path names a board process.
#[cfg(any(windows, test))]
pub fn is_board_image(image: &str) -> bool {
    let name = image.rsplit(['\\', '/']).next().unwrap_or_default();
    BOARD_IMAGES
        .iter()
        .any(|board| name.eq_ignore_ascii_case(board))
}

/// The checks right before terminating `pid`: its image is a board of the
/// current user, and the port still answers as, and is owned by, that pid.
#[cfg(any(windows, test))]
pub fn check_stop(
    pid: u32,
    process: &ProcessFacts,
    health: Option<u32>,
    owner: Option<Owner>,
) -> Result<(), String> {
    if !is_board_image(&process.image) {
        return Err(format!(
            "PID {pid} không phải node.exe hay pixel-agents.exe: không dừng."
        ));
    }
    if !process.current_user {
        return Err(format!(
            "PID {pid} không chạy dưới tài khoản của bạn: không dừng."
        ));
    }
    let owns_port = owner.is_some_and(|os| os.pid == pid && os.current_user);
    if health != Some(pid) || !owns_port {
        return Err(format!(
            "Board ở cổng đó không còn là PID {pid}: không dừng."
        ));
    }
    Ok(())
}

/// Stops the board `pid` on `port` after re-checking it (see `check_stop`).
#[cfg(windows)]
pub fn stop_verified(pid: u32, port: u16) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("Không dừng được board (PID {pid}): {error}.");
    // Opened before the re-check and held until the terminate: Windows does not
    // reuse a pid while a handle to it is open, so the process checked is the
    // process ended.
    let process = BoardProcess::open(pid).map_err(failed)?;
    let facts = process.facts().map_err(failed)?;
    check_stop(
        pid,
        &facts,
        crate::probe::health_pid(port),
        listen_owner(port),
    )?;
    process.terminate().map_err(failed)
}

/// No checked stop outside Windows yet.
#[cfg(not(windows))]
pub fn stop_verified(pid: u32, _port: u16) -> Result<(), String> {
    Err(format!(
        "Chưa dừng được board khác (PID {pid}) trên hệ điều hành này."
    ))
}

/// A process opened once, checked, then terminated through the same handle.
#[cfg(windows)]
pub struct BoardProcess(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl BoardProcess {
    /// Opens `pid` for query and terminate.
    pub fn open(pid: u32) -> std::io::Result<Self> {
        sys::open(pid, sys::STOP_ACCESS).map(Self)
    }

    /// Its image path and user.
    pub fn facts(&self) -> std::io::Result<ProcessFacts> {
        Ok(ProcessFacts {
            image: sys::image_path(&self.0)?,
            current_user: sys::is_current_user(&self.0),
        })
    }

    /// Ends the process (exit code 1), through the handle that was checked.
    pub fn terminate(&self) -> std::io::Result<()> {
        sys::terminate(&self.0)
    }
}

/// One row of the OS LISTEN table: local address, local port, owning pid.
pub type ListenRow = (Ipv4Addr, u16, u32);

/// The single pid that can receive a connection to `127.0.0.1:<port>`: a
/// listener on 127.0.0.1 or 0.0.0.0 (other 127.x addresses do not get it). `None` when nobody, or more than one
/// process, listens there (the answer could then come from either).
pub fn unique_listener(rows: impl IntoIterator<Item = ListenRow>, port: u16) -> Option<u32> {
    let mut pids = rows
        .into_iter()
        .filter(|(address, local_port, _)| {
            *local_port == port && (*address == Ipv4Addr::LOCALHOST || address.is_unspecified())
        })
        .map(|(_, _, pid)| pid);
    let first = pids.next()?;
    pids.all(|pid| pid == first).then_some(first)
}

/// The owner of the LISTEN socket that `127.0.0.1:<port>` reaches; `None`
/// when the OS cannot say (or on a platform without a query yet).
pub fn listen_owner(port: u16) -> Option<Owner> {
    let pid = unique_listener(sys::listen_rows().ok()?, port)?;
    Some(Owner {
        pid,
        current_user: sys::runs_as_current_user(pid),
    })
}

/// No owner query outside Windows yet: every board stays untrusted there.
#[cfg(not(windows))]
mod sys {
    use std::io;

    use super::ListenRow;

    pub fn listen_rows() -> io::Result<Vec<ListenRow>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn runs_as_current_user(_pid: u32) -> bool {
        false
    }
}

#[cfg(windows)]
mod sys {
    use std::io;
    use std::net::Ipv4Addr;
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::Security::{
        GetLengthSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        QueryFullProcessImageNameW, TerminateProcess,
    };

    use super::ListenRow;

    /// What stopping a board needs: read its image and user, then end it.
    pub const STOP_ACCESS: PROCESS_ACCESS_RIGHTS =
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
    /// Exit code of a board this app stopped.
    const STOPPED: u32 = 1;
    /// Longest Win32 path, in UTF-16 units.
    const MAX_PATH_UNITS: usize = 32_768;

    /// The table may grow between the size query and the read.
    const TABLE_ATTEMPTS: usize = 4;

    /// Every IPv4 LISTEN socket with its owning pid.
    #[expect(unsafe_code, reason = "Win32 TCP table query")]
    pub fn listen_rows() -> io::Result<Vec<ListenRow>> {
        let mut size = 0u32;
        for _ in 0..TABLE_ATTEMPTS {
            // u64 elements keep the table 8-aligned.
            let mut buffer = vec![0u64; byte_len(size)?.div_ceil(8)];
            // SAFETY: `buffer` has at least `size` writable bytes and `size` is a valid
            // in/out pointer; with `size` 0 the call only reports the size it needs.
            let status = unsafe {
                GetExtendedTcpTable(
                    buffer.as_mut_ptr().cast(),
                    &raw mut size,
                    0,
                    u32::from(AF_INET),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            match status {
                NO_ERROR => return rows(&buffer, size),
                ERROR_INSUFFICIENT_BUFFER => {}
                code => return Err(io::Error::other(format!("GetExtendedTcpTable: {code}"))),
            }
        }
        Err(io::Error::other(
            "GetExtendedTcpTable: the table kept growing",
        ))
    }

    /// The rows of a `MIB_TCPTABLE_OWNER_PID` the API wrote into `buffer`.
    #[expect(unsafe_code, reason = "reading the rows the API wrote")]
    fn rows(buffer: &[u64], size: u32) -> io::Result<Vec<ListenRow>> {
        let written = byte_len(size)?.min(size_of_val(buffer));
        let Some(header) = buffer.first().map(|word| word.to_ne_bytes()) else {
            return Ok(Vec::new());
        };
        let entries = u32::from_ne_bytes([header[0], header[1], header[2], header[3]]);
        let first_row = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        let room = written.saturating_sub(first_row) / size_of::<MIB_TCPROW_OWNER_PID>();
        let count = byte_len(entries)?.min(room);
        let header = buffer.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        // SAFETY: the buffer is 8-aligned and non-empty, so the `table` field
        // (offset `first_row`) is in bounds; `count` rows lie within the bytes the
        // API wrote (checked against `room`).
        let table = unsafe {
            std::slice::from_raw_parts(
                (&raw const (*header).table).cast::<MIB_TCPROW_OWNER_PID>(),
                count,
            )
        };
        Ok(table
            .iter()
            .filter_map(|row| {
                // Both fields hold network byte order in their first bytes.
                let address = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes());
                let port = u16::from_be(u16::try_from(row.dwLocalPort & 0xFFFF).ok()?);
                Some((address, port, row.dwOwningPid))
            })
            .collect())
    }

    fn byte_len(size: u32) -> io::Result<usize> {
        usize::try_from(size).map_err(io::Error::other)
    }

    /// Opens a process with `access`; dropping the handle closes it.
    #[expect(unsafe_code, reason = "Win32 process open")]
    pub fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> io::Result<OwnedHandle> {
        // SAFETY: OpenProcess has no pointer arguments; null means failure.
        let raw = unsafe { OpenProcess(access, 0, pid) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    /// Full path of the process executable.
    #[expect(unsafe_code, reason = "Win32 image path query")]
    pub fn image_path(process: &OwnedHandle) -> io::Result<String> {
        let mut buffer = vec![0u16; MAX_PATH_UNITS];
        let mut length = u32::try_from(buffer.len()).map_err(io::Error::other)?;
        // SAFETY: `buffer` has `length` writable UTF-16 units and `length` is a
        // valid in/out pointer; the handle has PROCESS_QUERY_LIMITED_INFORMATION.
        let ok = unsafe {
            QueryFullProcessImageNameW(
                process.as_raw_handle(),
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &raw mut length,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        buffer.truncate(byte_len(length)?);
        Ok(String::from_utf16_lossy(&buffer))
    }

    /// Ends the process behind `process`.
    #[expect(unsafe_code, reason = "Win32 process terminate")]
    pub fn terminate(process: &OwnedHandle) -> io::Result<()> {
        // SAFETY: `process` is a valid handle opened with PROCESS_TERMINATE.
        if unsafe { TerminateProcess(process.as_raw_handle(), STOPPED) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn runs_as_current_user(pid: u32) -> bool {
        open(pid, PROCESS_QUERY_LIMITED_INFORMATION).is_ok_and(|process| is_current_user(&process))
    }

    /// Whether `process` runs under the same user SID as this app.
    #[expect(unsafe_code, reason = "Win32 pseudo handle of this process")]
    pub fn is_current_user(process: &OwnedHandle) -> bool {
        // SAFETY: GetCurrentProcess has no arguments and returns a pseudo handle
        // that needs no closing.
        let me = unsafe { GetCurrentProcess() };
        match (user_sid(process.as_raw_handle()), user_sid(me)) {
            (Ok(theirs), Ok(mine)) => theirs == mine,
            _ => false,
        }
    }

    /// The user SID of the process's token, as bytes.
    #[expect(unsafe_code, reason = "Win32 token query")]
    fn user_sid(process: HANDLE) -> io::Result<Vec<u8>> {
        let mut raw: HANDLE = null_mut();
        // SAFETY: `process` is a valid process handle and `raw` a valid out pointer.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a fresh, valid handle that nothing else owns.
        let token = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut needed = 0u32;
        // SAFETY: a null buffer of length 0 only asks for the size needed.
        unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                null_mut(),
                0,
                &raw mut needed,
            )
        };
        if byte_len(needed)? < size_of::<TOKEN_USER>() {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0u64; byte_len(needed)?.div_ceil(8)];
        // SAFETY: `buffer` has at least `needed` writable, 8-aligned bytes.
        let ok = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &raw mut needed,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call succeeded, so a TOKEN_USER starts the aligned buffer.
        let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        // SAFETY: `sid` is the valid SID the API wrote inside `buffer`, still alive.
        let length = byte_len(unsafe { GetLengthSid(sid) })?;
        // SAFETY: the SID occupies `length` bytes at `sid`, inside `buffer`.
        Ok(unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), length) }.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 3197;
    const ANY: Ipv4Addr = Ipv4Addr::UNSPECIFIED;
    const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

    #[test]
    fn a_loopback_listener_owns_the_port() {
        assert_eq!(unique_listener([(LOOPBACK, PORT, 42)], PORT), Some(42));
    }

    #[test]
    fn an_any_address_listener_owns_the_port() {
        assert_eq!(unique_listener([(ANY, PORT, 42)], PORT), Some(42));
    }

    #[test]
    fn listeners_on_other_ports_or_addresses_are_ignored() {
        let rows = [
            (LOOPBACK, PORT, 42),
            (LOOPBACK, 4000, 7),
            (Ipv4Addr::new(127, 0, 0, 2), PORT, 8),
            (Ipv4Addr::new(192, 168, 1, 5), PORT, 9),
        ];
        assert_eq!(unique_listener(rows, PORT), Some(42));
    }

    #[test]
    fn two_processes_listening_on_the_port_is_ambiguous() {
        let rows = [(LOOPBACK, PORT, 42), (ANY, PORT, 99)];
        assert_eq!(unique_listener(rows, PORT), None);
    }

    #[test]
    fn one_process_listening_twice_still_owns_the_port() {
        let rows = [(LOOPBACK, PORT, 42), (ANY, PORT, 42)];
        assert_eq!(unique_listener(rows, PORT), Some(42));
    }

    #[test]
    fn nobody_listening_means_no_owner() {
        assert_eq!(unique_listener([], PORT), None);
    }

    fn board(image: &str) -> ProcessFacts {
        ProcessFacts {
            image: image.to_owned(),
            current_user: true,
        }
    }

    const NODE: &str = r"C:\Program Files\nodejs\node.exe";
    const MINE: Option<Owner> = Some(Owner {
        pid: 42,
        current_user: true,
    });

    #[test]
    fn node_and_pixel_agents_are_board_images() {
        assert!(
            is_board_image(NODE)
                && is_board_image(r"C:\x\NODE.EXE")
                && is_board_image(r"C:\tools\pixel-agents.exe")
        );
    }

    #[test]
    fn other_executables_are_not_board_images() {
        assert!(
            !is_board_image(r"C:\evil\notnode.exe")
                && !is_board_image(r"C:\node.exe\cmd.exe")
                && !is_board_image("")
        );
    }

    #[test]
    fn a_checked_board_may_be_stopped() {
        assert_eq!(check_stop(42, &board(NODE), Some(42), MINE), Ok(()));
    }

    #[test]
    fn a_process_that_is_not_a_board_is_not_stopped() {
        assert!(check_stop(42, &board(r"C:\Windows\explorer.exe"), Some(42), MINE).is_err());
    }

    #[test]
    fn a_process_of_another_user_is_not_stopped() {
        let theirs = ProcessFacts {
            current_user: false,
            ..board(NODE)
        };
        assert!(check_stop(42, &theirs, Some(42), MINE).is_err());
    }

    #[test]
    fn a_port_that_now_answers_with_another_pid_is_not_stopped() {
        assert!(check_stop(42, &board(NODE), Some(99), MINE).is_err());
    }

    #[test]
    fn a_port_whose_socket_moved_to_another_process_is_not_stopped() {
        let moved = Some(Owner {
            pid: 99,
            current_user: true,
        });
        assert!(check_stop(42, &board(NODE), Some(42), moved).is_err());
    }

    #[test]
    fn a_port_whose_owner_is_unknown_is_not_stopped() {
        assert!(check_stop(42, &board(NODE), Some(42), None).is_err());
    }

    /// A harmless child that would run for half a minute.
    #[cfg(windows)]
    fn sleeper() -> std::process::Child {
        std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn stop_refuses_a_process_that_is_not_a_board() {
        let mut child = sleeper();
        let refused = stop_verified(child.id(), 9).is_err();
        let still_running = child.try_wait().unwrap().is_none();
        child.kill().unwrap();
        assert!(refused && still_running);
    }

    #[cfg(windows)]
    #[test]
    fn a_checked_handle_terminates_its_process() {
        let mut child = sleeper();
        let process = BoardProcess::open(child.id()).unwrap();
        let facts = process.facts().unwrap();
        process.terminate().unwrap();
        let ended = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            child.try_wait().unwrap().is_some()
        });
        assert!(ended && facts.current_user && facts.image.to_lowercase().ends_with("ping.exe"));
    }

    #[cfg(windows)]
    #[test]
    fn the_os_names_this_process_as_the_owner_of_its_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(
            listen_owner(port),
            Some(Owner {
                pid: std::process::id(),
                current_user: true
            })
        );
    }
}
