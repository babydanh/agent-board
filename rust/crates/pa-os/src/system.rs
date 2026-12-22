//! Programs that ship with the operating system.

use std::fmt::Write as _;
use std::io;
use std::path::PathBuf;

/// The system directory when Windows cannot say (it always can in practice).
#[cfg(windows)]
const FALLBACK_SYSTEM_DIR: &str = r"C:\Windows\System32";

/// A fresh UUID v4 from the OS CSPRNG (`crypto.randomUUID`).
///
/// # Errors
///
/// The OS random source failed.
pub fn random_uuid() -> io::Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = bytes.iter().fold(String::with_capacity(32), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// `<system directory>\<name>` (`GetSystemDirectoryW`, normally
/// `C:\Windows\System32`). A program run by this path cannot be shadowed by a
/// same-named one in a directory earlier on PATH.
#[cfg(windows)]
#[must_use]
pub fn system_program(name: &str) -> PathBuf {
    system_dir().join(name)
}

/// Elsewhere `/bin/<name>`, then `/usr/bin/<name>`, so a PATH that holds only the agent CLIs
/// (or none) neither hides nor shadows a program such as `kill`; a name in neither stays a PATH
/// lookup, as Node finds it.
#[cfg(not(windows))]
#[must_use]
pub fn system_program(name: &str) -> PathBuf {
    ["/bin", "/usr/bin"]
        .iter()
        .map(|dir| std::path::Path::new(dir).join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "Win32 GetSystemDirectoryW")]
fn system_dir() -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = vec![0_u16; 260];
    loop {
        let capacity = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: `buffer` holds `capacity` writable u16s; the call writes at most that many.
        let written = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), capacity) };
        let written = usize::try_from(written).unwrap_or(0);
        if written == 0 {
            return PathBuf::from(FALLBACK_SYSTEM_DIR);
        }
        // Too small: `written` is the size needed, terminator included.
        if written >= buffer.len() {
            buffer.resize(written, 0);
            continue;
        }
        buffer.truncate(written);
        return PathBuf::from(OsString::from_wide(&buffer));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn system_program_should_be_an_absolute_path_to_the_name() {
        let reg = system_program("reg.exe");
        assert!(reg.is_absolute() && reg.ends_with("reg.exe"), "{reg:?}");
    }

    #[test]
    fn system_program_should_live_in_the_windows_directory() {
        let root = std::env::var("SystemRoot")
            .unwrap_or_default()
            .to_lowercase();
        let reg = system_program("reg.exe").to_string_lossy().to_lowercase();
        assert!(
            !root.is_empty() && reg.starts_with(&root),
            "{reg} not in {root}"
        );
    }
}

#[cfg(all(test, not(windows)))]
mod posix_tests {
    use super::*;

    /// A tree stop must not depend on PATH: the runners' serve may run with a PATH that holds
    /// only the agent CLIs (no /bin), and `kill` would then not be found at all.
    #[test]
    fn kill_should_be_found_without_path() {
        let kill = system_program("kill");
        assert!(kill.is_absolute() && kill.is_file(), "{kill:?}");
    }

    #[test]
    fn a_program_in_no_system_dir_should_stay_a_path_lookup() {
        assert_eq!(
            system_program("pa-no-such-program"),
            PathBuf::from("pa-no-such-program")
        );
    }
}
