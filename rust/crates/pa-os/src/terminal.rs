//! Puts a terminal right again after its program was ended from outside: what the program had
//! switched on (mouse reports, focus reports, the other screen) stays on, and the shell left there
//! prints every move of the mouse.

/// The other programs in the terminal of one that is about to be ended.
#[derive(Debug)]
pub struct Terminal {
    #[cfg_attr(not(windows), expect(dead_code, reason = "only Windows needs it"))]
    others: Vec<u32>,
}

/// Looked at while `pid` still runs. `None` where it has no terminal, or this process has its own.
#[must_use]
pub fn of(pid: u32) -> Option<Terminal> {
    imp::others(pid).map(|others| Terminal { others })
}

impl Terminal {
    /// Switches off what the ended program left on, and says `words` there.
    #[must_use]
    pub fn restore(self, words: &str) -> bool {
        imp::restore(&self.others, words)
    }
}

#[cfg(windows)]
mod imp {
    use std::fs::OpenOptions;
    use std::os::windows::io::AsRawHandle;
    use std::sync::{Mutex, PoisonError};

    use windows_sys::Win32::System::Console::{
        AttachConsole, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, FreeConsole,
        GetConsoleMode, GetConsoleProcessList, SetConsoleMode, WriteConsoleW,
    };

    /// Mouse reports, focus reports, bracketed paste and the key protocol off; the main screen and
    /// the cursor back.
    const RESET: &str = "\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l\x1b[?2004l\x1b[<u\x1b[?1049l\x1b[?25h\x1b[0m";

    /// A process is in one terminal at a time.
    static ONE: Mutex<()> = Mutex::new(());

    /// In the terminal of another process until dropped.
    struct Attached;

    impl Attached {
        #[expect(unsafe_code, reason = "Win32 has no safe call for another console")]
        fn to(pid: u32) -> Option<Self> {
            // SAFETY: takes a number only; it fails when this process has a console of its own.
            (unsafe { AttachConsole(pid) } != 0).then_some(Self)
        }
    }

    impl Drop for Attached {
        #[expect(unsafe_code, reason = "Win32 has no safe call for another console")]
        fn drop(&mut self) {
            // SAFETY: takes nothing; leaves the console joined above.
            unsafe { FreeConsole() };
        }
    }

    #[expect(unsafe_code, reason = "Win32 has no safe call for another console")]
    pub(super) fn others(pid: u32) -> Option<Vec<u32>> {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let _attached = Attached::to(pid)?;
        let mut pids = [0u32; 64];
        // SAFETY: the pointer and the length are of one live array.
        let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), 64) } as usize;
        let me = std::process::id();
        let found = pids.iter().take(count).copied();
        Some(found.filter(|one| *one != pid && *one != me).collect())
    }

    pub(super) fn restore(others: &[u32], words: &str) -> bool {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(_attached) = others.iter().find_map(|pid| Attached::to(*pid)) else {
            return false;
        };
        write(&format!("{RESET}\r\n{words}\r\n"))
    }

    #[expect(unsafe_code, reason = "Win32 has no safe call for another console")]
    fn write(text: &str) -> bool {
        let Ok(screen) = OpenOptions::new().read(true).write(true).open("CONOUT$") else {
            return false;
        };
        let handle = screen.as_raw_handle();
        let wide: Vec<u16> = text.encode_utf16().collect();
        let length = u32::try_from(wide.len()).unwrap_or(0);
        let (mut mode, mut written) = (0, 0);
        let wanted = ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        // SAFETY: the handle is of a file open until the end of this function; the pointers are of
        // live locals, and the length is that of the buffer.
        unsafe {
            GetConsoleMode(handle, &raw mut mode);
            SetConsoleMode(handle, mode | wanted);
            let done = WriteConsoleW(
                handle,
                wide.as_ptr(),
                length,
                &raw mut written,
                std::ptr::null(),
            );
            SetConsoleMode(handle, mode);
            done != 0
        }
    }
}

/// Elsewhere the program is asked to end and puts its terminal right itself.
#[cfg(not(windows))]
mod imp {
    pub(super) fn others(_pid: u32) -> Option<Vec<u32>> {
        None
    }

    pub(super) fn restore(_others: &[u32], _words: &str) -> bool {
        false
    }
}
