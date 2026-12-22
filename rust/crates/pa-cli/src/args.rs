//! The flags of `pixel-agents`, read with the same arity as `parseArgs` in
//! `server/src/cli.ts`. The host forwards argv verbatim; Node stays the one
//! place that validates values and prints usage and errors, so messages and
//! exit codes cannot drift. The host only needs to know which argument is the
//! `--rotate-token` flag.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

const ROTATE_TOKEN: &str = "--rotate-token";
/// Flags that take the next argument as their value.
const VALUE_FLAGS: [&str; 5] = ["--port", "-p", "--host", "--workspace", "--allowed-host"];

/// Host command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostArgs {
    argv: Vec<OsString>,
    /// Positions of `--rotate-token` used as a flag (not as another flag's value).
    rotate_at: Vec<usize>,
}

impl HostArgs {
    /// Reads argv (without the program name).
    #[must_use]
    pub fn parse(argv: Vec<OsString>) -> Self {
        let mut rotate_at = Vec::new();
        let mut i = 0;
        while i < argv.len() {
            let arg = argv[i].as_os_str();
            if arg == OsStr::new(ROTATE_TOKEN) {
                rotate_at.push(i);
            } else if takes_value(arg, argv.get(i + 1)) {
                i += 1;
            }
            i += 1;
        }
        Self { argv, rotate_at }
    }

    /// Arguments for the first spawn: everything, unchanged.
    #[must_use]
    pub fn first_spawn(&self) -> &[OsString] {
        &self.argv
    }

    /// Arguments for a restart: `--rotate-token` removed, so a restart never
    /// rotates the token again and open tabs keep their privileges.
    #[must_use]
    pub fn restart(&self) -> Vec<OsString> {
        self.argv
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.rotate_at.contains(i))
            .map(|(_, arg)| arg.clone())
            .collect()
    }
}

/// Mirrors cli.ts: `--host` consumes its value only when it is non-empty; the
/// other value flags consume the next argument whenever there is one.
fn takes_value(flag: &OsStr, next: Option<&OsString>) -> bool {
    let Some(next) = next else { return false };
    if flag == OsStr::new("--host") {
        return !next.is_empty();
    }
    VALUE_FLAGS
        .iter()
        .any(|value_flag| flag == OsStr::new(value_flag))
}

/// The command line of `pixel-agents orchestra`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrchestraArgs {
    /// `--port`; 0 takes a free one.
    pub port: u16,
    /// `--home`: the home whose `.pixel-agents` is used instead of the user's.
    pub home: Option<PathBuf>,
}

impl OrchestraArgs {
    /// Reads argv after `orchestra`.
    ///
    /// # Errors
    /// An unknown argument, or a value that is missing or no port.
    pub fn parse(argv: &[OsString]) -> Result<Self, String> {
        let mut read = Self::default();
        let mut argv = argv.iter();
        while let Some(flag) = argv.next() {
            let value = argv.next().filter(|value| !value.is_empty());
            let value = value.ok_or_else(|| format!("{}: thiếu giá trị", flag.display()))?;
            match flag.to_str() {
                Some("--port") => {
                    let port = value.to_str().and_then(|value| value.parse().ok());
                    read.port = port.ok_or("--port: cần số từ 0 đến 65535")?;
                }
                Some("--home") => read.home = Some(PathBuf::from(value)),
                _ => return Err(format!("{}: không có tham số này", flag.display())),
            }
        }
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orchestra(list: &[&str]) -> Result<OrchestraArgs, String> {
        OrchestraArgs::parse(&list.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn orchestra_takes_a_port_and_a_home() {
        assert_eq!(orchestra(&[]), Ok(OrchestraArgs::default()));
        let home = Some(PathBuf::from("C:/t"));
        assert_eq!(
            orchestra(&["--port", "4100", "--home", "C:/t"]),
            Ok(OrchestraArgs { port: 4100, home })
        );
    }

    #[test]
    fn orchestra_refuses_what_it_does_not_know() {
        for bad in [
            &["--port"][..],
            &["--port", "x"],
            &["--port", "70000"],
            &["--home"],
            &["--home", ""],
            &["--host", "0.0.0.0"],
        ] {
            assert!(orchestra(bad).is_err(), "{bad:?}");
        }
    }

    fn args(list: &[&str]) -> HostArgs {
        HostArgs::parse(list.iter().map(OsString::from).collect())
    }

    fn strings(list: &[OsString]) -> Vec<&str> {
        list.iter()
            .map(|arg| arg.to_str().unwrap_or_default())
            .collect()
    }

    #[test]
    fn restart_drops_the_rotate_token_flag() {
        let parsed = args(&["--port", "3197", "--rotate-token", "--hide-token"]);
        assert_eq!(
            strings(&parsed.restart()),
            ["--port", "3197", "--hide-token"]
        );
    }

    #[test]
    fn first_spawn_keeps_every_argument() {
        let parsed = args(&["--rotate-token", "--no-terminal"]);
        assert_eq!(
            strings(parsed.first_spawn()),
            ["--rotate-token", "--no-terminal"]
        );
    }

    #[test]
    fn rotate_token_as_a_flag_value_is_kept_on_restart() {
        let parsed = args(&["--host", "--rotate-token", "--workspace", "--rotate-token"]);
        assert_eq!(
            strings(&parsed.restart()),
            ["--host", "--rotate-token", "--workspace", "--rotate-token"]
        );
    }

    #[test]
    fn empty_host_value_is_not_consumed() {
        let parsed = args(&["--host", "", "--rotate-token"]);
        assert_eq!(strings(&parsed.restart()), ["--host", ""]);
    }
}
