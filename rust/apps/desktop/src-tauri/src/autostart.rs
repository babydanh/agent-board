//! "Mở cùng Windows": one value in the user's own Run key, there only while it is switched on. No
//! plugin: the usual one writes for the whole machine when it can, and leaves the path unquoted.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use pa_server::orchestra::StartWithSystem;
use windows_registry::CURRENT_USER;

/// Given at sign-in: the app waits in the tray.
pub const IN_TRAY: &str = "--tray";
/// The product's name: the uninstaller removes the value that has it.
const NAME: &str = "Orchestra";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// What the user switched off in the Task Manager.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const REFUSED: &str = "Windows không cho đổi";

/// The value named [`NAME`] of a key of the user.
trait Values: std::fmt::Debug + Send + Sync {
    fn read(&self, key: &str) -> io::Result<Option<Vec<u8>>>;
    /// `None` also for a value that is not text.
    fn read_text(&self, key: &str) -> io::Result<Option<String>>;
    fn write(&self, key: &str, text: &str) -> io::Result<()>;
    /// One that is not there is as good as removed.
    fn remove(&self, key: &str) -> io::Result<()>;
}

#[derive(Debug)]
struct AtSignIn<V> {
    values: V,
    program: PathBuf,
}

impl<V> AtSignIn<V> {
    fn command(&self) -> String {
        format!("\"{}\" {IN_TRAY}", self.program.display())
    }
}

impl<V: Values> StartWithSystem for AtSignIn<V> {
    fn is_on(&self) -> Result<bool, String> {
        let approved = self.values.read(APPROVED).map_err(refused)?;
        // An odd first byte: switched off in the Task Manager.
        let off = approved.is_some_and(|value| value.first().is_some_and(|b| b % 2 == 1));
        // An entry of a copy that was moved or removed starts nothing.
        let entry = self.values.read_text(RUN).map_err(refused)?;
        Ok(!off && entry == Some(self.command()))
    }

    fn turn(&self, on: bool) -> Result<(), String> {
        let turned = if on {
            self.values.write(RUN, &self.command())
        } else {
            self.values.remove(RUN)
        };
        // Also when on: what the Task Manager remembers would win.
        turned
            .and_then(|()| self.values.remove(APPROVED))
            .map_err(refused)
    }
}

fn refused(_: io::Error) -> String {
    REFUSED.to_owned()
}

/// The registry, under the user's own root.
#[derive(Debug)]
struct Registry;

/// `None` for a key or value that is not there.
fn found<T>(result: windows_registry::Result<T>) -> io::Result<Option<T>> {
    const NOT_FOUND: u32 = 0x8007_0002;
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code().0.cast_unsigned() == NOT_FOUND => Ok(None),
        Err(error) => Err(error.into()),
    }
}

impl Values for Registry {
    fn read(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        let value = CURRENT_USER.open(key).and_then(|key| key.get_value(NAME));
        Ok(found(value)?.map(|value| value.to_vec()))
    }

    fn read_text(&self, key: &str) -> io::Result<Option<String>> {
        let value = CURRENT_USER.open(key).and_then(|key| key.get_value(NAME));
        Ok(found(value)?.and_then(|value| String::try_from(value).ok()))
    }

    fn write(&self, key: &str, text: &str) -> io::Result<()> {
        Ok(CURRENT_USER.create(key)?.set_string(NAME, text)?)
    }

    fn remove(&self, key: &str) -> io::Result<()> {
        let key = CURRENT_USER.options().write().open(key);
        found(key.and_then(|key| key.remove_value(NAME))).map(drop)
    }
}

/// The choice for this program. A debug build has none: it would leave the path of a build folder.
pub fn at_sign_in() -> Option<Arc<dyn StartWithSystem>> {
    if cfg!(debug_assertions) {
        return None;
    }
    let program = std::env::current_exe().ok()?;
    Some(Arc::new(AtSignIn {
        values: Registry,
        program,
    }))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    /// In place of the registry, which a test never writes to.
    #[derive(Debug, Default)]
    struct Memory(Mutex<HashMap<String, Vec<u8>>>);

    impl Values for Memory {
        fn read(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
            Ok(self.0.lock().unwrap().get(key).cloned())
        }

        fn read_text(&self, key: &str) -> io::Result<Option<String>> {
            Ok(self.read(key)?.and_then(|v| String::from_utf8(v).ok()))
        }

        fn write(&self, key: &str, text: &str) -> io::Result<()> {
            self.0.lock().unwrap().insert(key.to_owned(), text.into());
            Ok(())
        }

        fn remove(&self, key: &str) -> io::Result<()> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    fn stand_in() -> AtSignIn<Memory> {
        AtSignIn {
            values: Memory::default(),
            program: PathBuf::from(r"C:\Users\An Bình\Orchestra.exe"),
        }
    }

    #[test]
    fn it_is_off_until_it_is_switched_on() {
        assert_eq!(stand_in().is_on(), Ok(false));
    }

    #[test]
    fn it_starts_this_program_in_the_tray() {
        let start = stand_in();
        assert_eq!(start.turn(true), Ok(()));
        assert_eq!(start.is_on(), Ok(true));
        let command = start.values.read(RUN).unwrap().unwrap();
        let command = String::from_utf8(command).unwrap();
        assert_eq!(command, r#""C:\Users\An Bình\Orchestra.exe" --tray"#);
    }

    #[test]
    fn an_entry_that_starts_something_else_is_off() {
        let start = stand_in();
        for command in [
            r#""C:\Old\Orchestra.exe" --tray"#,
            r#""C:\Users\An Bình\Orchestra.exe""#,
        ] {
            start.values.write(RUN, command).unwrap();
            assert_eq!(start.is_on(), Ok(false), "{command}");
        }
        start.turn(true).unwrap();
        assert_eq!(start.is_on(), Ok(true));
    }

    #[test]
    fn switching_off_leaves_nothing_behind() {
        let start = stand_in();
        start.turn(true).unwrap();
        start.values.write(APPROVED, "\u{2}").unwrap();
        assert_eq!(start.turn(false), Ok(()));
        assert!(start.values.0.lock().unwrap().is_empty());
    }

    #[test]
    fn what_the_task_manager_switched_off_is_off_until_it_is_switched_on_here() {
        let start = stand_in();
        start.turn(true).unwrap();
        start.values.write(APPROVED, "\u{3}").unwrap();
        assert_eq!(start.is_on(), Ok(false));
        start.turn(true).unwrap();
        assert_eq!(start.is_on(), Ok(true));
    }

    #[test]
    fn the_entry_has_the_name_the_uninstaller_removes() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["productName"], NAME);
    }

    #[test]
    fn a_debug_build_never_offers_it() {
        assert!(at_sign_in().is_none());
    }

    #[test]
    fn a_value_that_is_not_there_reads_as_nothing() {
        // Reads only; the key is made up.
        assert!(matches!(
            Registry.read(r"Software\Orchestra-no-such-key"),
            Ok(None)
        ));
    }
}
