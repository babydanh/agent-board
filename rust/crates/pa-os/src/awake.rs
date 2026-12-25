//! Asks the system not to sleep while an [`Awake`] lives. The screen may still turn off.

/// The request; dropping it releases it.
#[derive(Debug)]
pub struct Awake {
    _held: imp::Hold,
}

/// `None` where this system cannot be asked.
#[must_use]
pub fn hold() -> Option<Awake> {
    imp::hold().map(|held| Awake { _held: held })
}

#[cfg(windows)]
mod imp {
    use std::sync::mpsc::{self, Sender};

    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    /// The request belongs to the thread that made it, so that one waits for this end to drop.
    #[derive(Debug)]
    pub(super) struct Hold(#[expect(dead_code, reason = "held for its drop")] Sender<()>);

    #[expect(unsafe_code, reason = "Win32 has no safe call to stay awake")]
    pub(super) fn hold() -> Option<Hold> {
        let (keep, dropped) = mpsc::channel::<()>();
        let wait = move || {
            // SAFETY: takes flags only, and acts on the calling thread.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = dropped.recv();
            // SAFETY: as above.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        };
        std::thread::Builder::new()
            .name("awake".to_owned())
            .spawn(wait)
            .ok()?;
        Some(Hold(keep))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::process::{Child, Command, Stdio};

    #[derive(Debug)]
    pub(super) struct Hold(Child);

    pub(super) fn hold() -> Option<Hold> {
        // `-w`: it ends by itself if this app dies without dropping.
        let me = std::process::id().to_string();
        let child = Command::new("/usr/bin/caffeinate")
            .args(["-i", "-w", &me])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        child.ok().map(Hold)
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    #[derive(Debug)]
    pub(super) struct Hold;

    pub(super) fn hold() -> Option<Hold> {
        None
    }
}
