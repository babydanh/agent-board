//! The flags of `pixel-agents`, read with the same arity as `parseArgs` in
//! `server/src/cli.ts`. The host forwards argv verbatim; Node stays the one
//! place that validates values and prints usage and errors, so messages and
//! exit codes cannot drift. The host only needs to know which argument is the
//! `--rotate-token` flag.

use std::ffi::{OsStr, OsString};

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

#[cfg(test)]
mod tests {
    use super::*;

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
