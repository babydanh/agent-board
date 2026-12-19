//! The guarded read-modify-write of `~/.claude/settings.json`: a port of `mutateClaudeSettings`
//! and `writeClaudeSettings` in `server/src/providers/hook/claude/claudeHookInstaller.ts`.
//!
//! Node writes the same file (the hook installer), so the rules are the same: up to three
//! attempts, a re-read right before the rename that turns a write by someone else into a retry, a
//! one-time backup of the user's original, a temp file next to it, and the user's file mode.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use regex::Regex;

use super::error::LibraryError;
use super::jsre::{DOT, WS, re, trim_js};
use super::ojson::Json;
use super::paths;

/// `SETTINGS_BACKUP_SUFFIX`.
const BACKUP_SUFFIX: &str = ".pixel-agents.backup";
/// `SETTINGS_TMP_SUFFIX`.
const TMP_SUFFIX: &str = ".pixel-agents-tmp";
/// One read-modify-write of the settings at a time in this process: Node ran them one after the
/// other on its event loop, while here every request is its own task on the blocking pool.
static SETTINGS_WRITES: Mutex<()> = Mutex::new(());

/// `SETTINGS_MUTATE_ATTEMPTS`.
const ATTEMPTS: u32 = 3;
/// `SETTINGS_MUTATE_RETRY_DELAY_MS`.
const RETRY_DELAY: Duration = Duration::from_millis(100);
/// `SETTINGS_FRESH_FILE_MODE`.
#[cfg(unix)]
const FRESH_FILE_MODE: u32 = 0o600;

/// What one write attempt can end in besides success.
enum WriteError {
    /// The file changed after it was read: read it again and redo the change.
    Concurrent,
    /// Anything else, which a retry would only repeat.
    Failed(LibraryError),
}

impl From<io::Error> for WriteError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.into())
    }
}

fn settings_path(home: &str) -> String {
    paths::join(home, &[".claude", "settings.json"])
}

/// The raw file text, or `None` when it does not exist.
fn read_raw(path: &str) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn parse(raw: Option<&str>) -> Result<Json, LibraryError> {
    match raw {
        None => Ok(Json::Obj(Vec::new())),
        Some(text) => Json::parse(text).map_err(|detail| {
            LibraryError::other(format!("Couldn't parse ~/.claude/settings.json: {detail}"))
        }),
    }
}

/// `mutateClaudeSettings(mutate, home)`: `mutate` edits the parsed settings in place and returns
/// whether anything changed; the result says whether a write happened.
///
/// # Errors
/// The error `mutate` returns, a settings file that stays unreadable or unparseable, a file that
/// keeps changing under the write, or any write failure.
pub(crate) fn mutate(
    home: &str,
    change: &mut dyn FnMut(&mut Json) -> Result<bool, LibraryError>,
) -> Result<bool, LibraryError> {
    mutate_hooked(home, change, &mut || {})
}

/// [`mutate`] with `before_verify` run right before the write checks the file did not change
/// (the tests write the file there to play the other writer).
pub(crate) fn mutate_hooked(
    home: &str,
    change: &mut dyn FnMut(&mut Json) -> Result<bool, LibraryError>,
    before_verify: &mut dyn FnMut(),
) -> Result<bool, LibraryError> {
    let _writing = SETTINGS_WRITES
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let path = settings_path(home);
    let mut last: Option<LibraryError> = None;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(RETRY_DELAY);
        }
        let read = read_raw(&path).map_err(LibraryError::from).and_then(|raw| {
            let settings = parse(raw.as_deref())?;
            Ok((raw, settings))
        });
        let (raw, mut settings) = match read {
            Ok(pair) => pair,
            Err(error) => {
                last = Some(error);
                continue;
            }
        };
        if !settings.is_record() {
            return Err(LibraryError::other("settings.json is not an object"));
        }
        if !change(&mut settings)? {
            return Ok(false);
        }
        match write(&path, &settings, raw.as_deref(), before_verify) {
            Ok(()) => return Ok(true),
            Err(WriteError::Concurrent) => {
                last = Some(LibraryError::other(
                    "~/.claude/settings.json is being modified by another process",
                ));
            }
            Err(WriteError::Failed(error)) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| LibraryError::other("Couldn't parse ~/.claude/settings.json")))
}

fn write(
    path: &str,
    settings: &Json,
    expected: Option<&str>,
    before_verify: &mut dyn FnMut(),
) -> Result<(), WriteError> {
    // Our own name: Node's hook installer, another process, uses the bare suffix for its temp file.
    let tmp = format!("{path}{TMP_SUFFIX}-rs-{}", std::process::id());
    remove_if_present(&tmp);
    let dir = paths::dirname(path);
    if !Path::new(&dir).exists() {
        create_private_dir(&dir)?;
    }
    // The backup decision is about what is being replaced (the file as read), not what is written.
    let replacing_only_ours = expected
        .and_then(|raw| Json::parse(raw).ok())
        .is_some_and(|parsed| holds_only_our_hooks(&parsed));
    if expected.is_none() || !replacing_only_ours {
        backup_once(path).map_err(WriteError::Failed)?;
    }
    let result = write_tmp_and_rename(path, &tmp, settings, expected, before_verify);
    if result.is_err() {
        remove_if_present(&tmp);
    }
    result
}

fn write_tmp_and_rename(
    path: &str,
    tmp: &str,
    settings: &Json,
    expected: Option<&str>,
    before_verify: &mut dyn FnMut(),
) -> Result<(), WriteError> {
    let existing_mode = existing_mode(path);
    write_private(tmp, settings.to_pretty().as_bytes())?;
    apply_mode(tmp, existing_mode)?;
    before_verify();
    if read_raw(path)?.as_deref() != expected {
        return Err(WriteError::Concurrent);
    }
    fs::rename(tmp, path)?;
    Ok(())
}

fn remove_if_present(path: &str) {
    let _ = fs::remove_file(path);
}

#[cfg(unix)]
fn create_private_dir(dir: &str) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &str) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// The mode of the file being replaced, `None` when it does not exist (or on Windows).
#[cfg(unix)]
fn existing_mode(path: &str) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::metadata(path)
        .ok()
        .map(|meta| meta.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn existing_mode(_path: &str) -> Option<u32> {
    None
}

/// Creates `path` readable by its owner only, so the full settings never sit world-readable.
#[cfg(unix)]
fn write_private(path: &str, content: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(FRESH_FILE_MODE)
        .open(path)?;
    file.write_all(content)
}

#[cfg(not(unix))]
fn write_private(path: &str, content: &[u8]) -> io::Result<()> {
    fs::write(path, content)
}

/// Creates `path` exclusively, readable by its owner only until its mode is set.
#[cfg(unix)]
fn create_new_private(path: &str) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FRESH_FILE_MODE)
        .open(path)
}

#[cfg(not(unix))]
fn create_new_private(path: &str) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// Gives the temp file the mode of the file it replaces (a fresh file keeps 0600).
#[cfg(unix)]
fn apply_mode(path: &str, mode: Option<u32>) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(
        path,
        fs::Permissions::from_mode(mode.unwrap_or(FRESH_FILE_MODE)),
    )
}

#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the same signature as the unix version"
)]
fn apply_mode(_path: &str, _mode: Option<u32>) -> io::Result<()> {
    Ok(())
}

/// `backupClaudeSettingsOnce`: copy the file aside unless a backup exists, with the mode of the
/// original (as `copyFileSync` gives it); any failure fails the write and leaves no backup.
pub(crate) fn backup_once(path: &str) -> Result<(), LibraryError> {
    if !Path::new(path).exists() {
        return Ok(());
    }
    let backup = format!("{path}{BACKUP_SUFFIX}");
    let created = create_new_private(&backup);
    match created {
        Ok(mut target) => {
            let copied = fs::File::open(path)
                .and_then(|mut source| io::copy(&mut source, &mut target))
                .and_then(|_| apply_mode(&backup, existing_mode(path)));
            if let Err(error) = copied {
                // A half-written backup would count as the user's original from now on.
                drop(target);
                remove_if_present(&backup);
                return Err(error.into());
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if fs::metadata(&backup).is_ok_and(|meta| meta.is_file()) {
                Ok(())
            } else {
                Err(LibraryError::other(format!(
                    "{backup} exists but is not a regular file"
                )))
            }
        }
        Err(error) => Err(error.into()),
    }
}

/// The path suffix the board's hook script has: `/.pixel-agents/hooks/claude-hook.js`.
const HOOK_PATH_SUFFIX: &str = "/.pixel-agents/hooks/claude-hook.js";
/// The script's legacy name, as a path suffix.
const LEGACY_HOOK_PATH_SUFFIX: &str = "/pixel-agents-hook.js";

static NODE_INVOCATION: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r#"^"?(?:[^"]*[/\\])?node(?:\.exe)?"?[{WS}]+({DOT}+)$"#
    ))
});
static DRIVE_PATH: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-zA-Z]:/"));

/// `readToken`: a quoted string, or the characters up to the first terminator.
fn read_token(raw: &str) -> Option<String> {
    let quote = raw.chars().next();
    if let Some(open @ ('"' | '\'')) = quote {
        let rest = &raw[1..];
        let end = rest.find(open)?;
        return (end > 0).then(|| rest[..end].to_owned());
    }
    let end = raw
        .find([' ', '\t', '"', '\'', ';', '&', '|', '>', '<', ')'])
        .unwrap_or(raw.len());
    (end > 0).then(|| raw[..end].to_owned())
}

/// `firstCommandToken`: the absolute script path of a `node <script>` or bare command.
fn first_command_token(command: &str) -> Option<String> {
    let trimmed = trim_js(command);
    let raw = NODE_INVOCATION
        .captures(trimmed)
        .and_then(|caps| caps.get(1))
        .map_or(trimmed, |argument| argument.as_str());
    let normalized = read_token(trim_js(raw))?.replace('\\', "/");
    (normalized.starts_with('/') || DRIVE_PATH.is_match(&normalized)).then_some(normalized)
}

/// `isOurHookCommand`.
fn is_our_hook_command(command: &str) -> bool {
    first_command_token(command).is_some_and(|token| {
        let lower = token.to_lowercase();
        lower.ends_with(HOOK_PATH_SUFFIX) || lower.ends_with(LEGACY_HOOK_PATH_SUFFIX)
    })
}

/// `isOurHook`: a hook object that runs our script.
fn is_our_hook(hook: &Json) -> bool {
    hook.is_record()
        && hook
            .get("command")
            .and_then(Json::as_str)
            .is_some_and(is_our_hook_command)
}

/// Whether `settings` holds nothing a backup could preserve: only `hooks`, all of the shape the hook
/// installer writes and running its script (`settingsHoldOnlyOurHooks`).
pub(crate) fn holds_only_our_hooks(settings: &Json) -> bool {
    if settings.entries().iter().any(|(key, _)| *key != "hooks") {
        return false;
    }
    let Some(hooks) = settings.get("hooks") else {
        return true;
    };
    if !hooks.is_record() {
        return false;
    }
    hooks
        .entries()
        .into_iter()
        .all(|(_, entries)| entries_are_ours(entries))
}

/// The fields `makeHookEntry(event)` writes on an entry (besides `hooks`) and on its hook, for any
/// event but `SessionEnd`; `command` and `timeout` vary across installs and are not compared.
fn entry_field_matches(key: &str, value: &Json) -> bool {
    key == "matcher" && *value == Json::Str(String::new())
}

fn hook_field_matches(key: &str, value: &Json) -> bool {
    match key {
        "type" => *value == Json::Str("command".to_owned()),
        "async" => *value == Json::Bool(true),
        _ => false,
    }
}

fn entries_are_ours(entries: &Json) -> bool {
    let Some(entries) = entries.as_array().filter(|items| !items.is_empty()) else {
        return false;
    };
    entries.iter().all(|entry| {
        if !entry.is_record() {
            return false;
        }
        let fields_ok = entry
            .entries()
            .into_iter()
            .all(|(key, value)| key == "hooks" || entry_field_matches(key, value));
        let hooks = entry
            .get("hooks")
            .and_then(Json::as_array)
            .filter(|items| !items.is_empty());
        fields_ok
            && hooks.is_some_and(|hooks| {
                hooks.iter().all(|hook| {
                    is_our_hook(hook)
                        && hook.entries().into_iter().all(|(key, value)| {
                            key == "command" || key == "timeout" || hook_field_matches(key, value)
                        })
                })
            })
    })
}
