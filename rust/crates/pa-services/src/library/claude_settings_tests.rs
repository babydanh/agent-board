use std::cell::Cell;
use std::fs;
use std::time::Duration;

use super::claude_settings::{backup_once, holds_only_our_hooks, mutate, mutate_hooked};
use super::error::LibraryError;
use super::ojson::Json;
use super::test_support::TempDir;

const OUR: &str = r#"{"type":"command","command":"node \"C:/Users/x/.pixel-agents/hooks/claude-hook.js\"","timeout":5,"async":true}"#;

fn settings_file(home: &TempDir) -> std::path::PathBuf {
    home.path().join(".claude").join("settings.json")
}

fn backup_file(home: &TempDir) -> std::path::PathBuf {
    home.path()
        .join(".claude")
        .join("settings.json.pixel-agents.backup")
}

/// Node's temp file name (the hook installer's `SETTINGS_TMP_SUFFIX`).
fn tmp_file(home: &TempDir) -> std::path::PathBuf {
    home.path()
        .join(".claude")
        .join("settings.json.pixel-agents-tmp")
}

/// Every temp file of a settings write left in `~/.claude`, Node's or Rust's.
fn temp_files(home: &TempDir) -> Vec<String> {
    fs::read_dir(home.path().join(".claude"))
        .expect("dir")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.contains("pixel-agents-tmp"))
        .collect()
}

/// A `before_verify` hook that sleeps `millis` on its first call only.
fn pause_once(millis: u64) -> impl FnMut() {
    let mut first = true;
    move || {
        if std::mem::take(&mut first) {
            std::thread::sleep(Duration::from_millis(millis));
        }
    }
}

fn set_key(key: &'static str, value: f64) -> impl FnMut(&mut Json) -> Result<bool, LibraryError> {
    move |settings| {
        settings.set(key, Json::Num(value));
        Ok(true)
    }
}

#[test]
fn mutate_should_create_the_file_as_two_space_json_without_a_trailing_newline_and_without_a_backup()
{
    let home = TempDir::new("settings");
    assert_eq!(mutate(&home.text(), &mut set_key("a", 1.0)), Ok(true));
    assert_eq!(
        fs::read_to_string(settings_file(&home)).expect("written"),
        "{\n  \"a\": 1\n}"
    );
    assert!(!backup_file(&home).exists());
}

#[test]
fn mutate_should_back_up_the_original_once_and_never_overwrite_it() {
    let home = TempDir::new("settings");
    let original = "{\n  \"permissions\": {\n    \"allow\": [\"Bash(ls)\"]\n  }\n}";
    home.write(".claude/settings.json", original);
    assert_eq!(mutate(&home.text(), &mut set_key("a", 1.0)), Ok(true));
    assert_eq!(mutate(&home.text(), &mut set_key("b", 2.0)), Ok(true));
    assert_eq!(
        fs::read_to_string(backup_file(&home)).expect("backup"),
        original
    );
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(settings_file(&home)).expect("read"))
            .expect("json");
    assert_eq!(after["a"], 1);
    assert_eq!(after["b"], 2);
    assert_eq!(after["permissions"]["allow"][0], "Bash(ls)");
}

#[test]
fn mutate_should_keep_the_key_order_of_the_user_file() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"z":1,"a":2}"#);
    mutate(&home.text(), &mut set_key("m", 3.0)).expect("written");
    let text = fs::read_to_string(settings_file(&home)).expect("read");
    assert_eq!(text, "{\n  \"z\": 1,\n  \"a\": 2,\n  \"m\": 3\n}");
}

#[test]
fn mutate_should_not_write_when_the_callback_reports_no_change() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"a":1}"#);
    assert_eq!(mutate(&home.text(), &mut |_| Ok(false)), Ok(false));
    assert_eq!(
        fs::read_to_string(settings_file(&home)).expect("read"),
        r#"{"a":1}"#
    );
    assert!(!backup_file(&home).exists());
}

#[test]
fn mutate_should_refuse_an_unparseable_file_after_three_attempts_and_leave_it_alone() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", "{ not json");
    let attempts = Cell::new(0);
    let result = mutate(&home.text(), &mut |_| {
        attempts.set(attempts.get() + 1);
        Ok(true)
    });
    assert!(matches!(result, Err(LibraryError::Other(_))));
    assert_eq!(attempts.get(), 0);
    assert_eq!(
        fs::read_to_string(settings_file(&home)).expect("read"),
        "{ not json"
    );
}

#[test]
fn mutate_should_redo_the_change_on_the_fresh_content_when_the_file_changes_before_the_rename() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"a":1}"#);
    let calls = Cell::new(0);
    let mut intruder = || {
        if calls.get() == 1 {
            fs::write(settings_file(&home), r#"{"a":1,"other":2}"#).expect("other writer");
        }
    };
    let result = mutate_hooked(
        &home.text(),
        &mut |settings| {
            calls.set(calls.get() + 1);
            settings.set("b", Json::Num(3.0));
            Ok(true)
        },
        &mut intruder,
    );
    assert_eq!(result, Ok(true));
    assert_eq!(calls.get(), 2);
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(settings_file(&home)).expect("read"))
            .expect("json");
    assert_eq!(after["other"], 2);
    assert_eq!(after["b"], 3);
    assert_eq!(temp_files(&home), Vec::<String>::new());
}

#[test]
fn mutate_should_give_up_when_the_file_keeps_changing_and_leave_no_temp_file() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"a":1}"#);
    let writes = Cell::new(0);
    let mut intruder = || {
        writes.set(writes.get() + 1);
        fs::write(
            settings_file(&home),
            format!("{{\"a\":{}}}", writes.get() + 1),
        )
        .expect("other writer");
    };
    let result = mutate_hooked(&home.text(), &mut set_key("b", 1.0), &mut intruder);
    assert!(matches!(result, Err(LibraryError::Other(_))));
    assert_eq!(writes.get(), 3);
    assert_eq!(temp_files(&home), Vec::<String>::new());
}

#[test]
fn mutate_should_pass_the_error_of_the_callback_on_and_write_nothing() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"a":1}"#);
    let result = mutate(&home.text(), &mut |_| {
        Err(LibraryError::user("không hợp lệ"))
    });
    assert_eq!(result, Err(LibraryError::user("không hợp lệ")));
    assert_eq!(
        fs::read_to_string(settings_file(&home)).expect("read"),
        r#"{"a":1}"#
    );
    assert!(!backup_file(&home).exists());
}

fn parsed(text: &str) -> Json {
    Json::parse(text).expect("valid json")
}

#[test]
fn holds_only_our_hooks_should_accept_an_empty_file_and_our_own_entries() {
    assert!(holds_only_our_hooks(&parsed("{}")));
    assert!(holds_only_our_hooks(&parsed(r#"{"hooks":{}}"#)));
    let ours = format!(r#"{{"hooks":{{"Stop":[{{"matcher":"","hooks":[{OUR}]}}]}}}}"#);
    assert!(holds_only_our_hooks(&parsed(&ours)));
}

#[test]
fn holds_only_our_hooks_should_refuse_user_content() {
    let with_key =
        format!(r#"{{"model":"x","hooks":{{"Stop":[{{"matcher":"","hooks":[{OUR}]}}]}}}}"#);
    assert!(!holds_only_our_hooks(&parsed(&with_key)));
    let foreign = r#"{"hooks":{"Stop":[{"matcher":"","hooks":[{"type":"command","command":"node /x/other.js","timeout":5,"async":true}]}]}}"#;
    assert!(!holds_only_our_hooks(&parsed(foreign)));
    let extra_field =
        format!(r#"{{"hooks":{{"Stop":[{{"matcher":"","extra":1,"hooks":[{OUR}]}}]}}}}"#);
    assert!(!holds_only_our_hooks(&parsed(&extra_field)));
    assert!(!holds_only_our_hooks(&parsed(r#"{"hooks":{"Stop":[]}}"#)));
}

#[test]
fn mutate_should_keep_both_changes_when_two_threads_write_at_once() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"x":0}"#);
    let text = home.text();
    let (first, second) = std::thread::scope(|scope| {
        let first =
            scope.spawn(|| mutate_hooked(&text, &mut set_key("a", 1.0), &mut pause_once(300)));
        std::thread::sleep(Duration::from_millis(50));
        let second =
            scope.spawn(|| mutate_hooked(&text, &mut set_key("b", 2.0), &mut pause_once(600)));
        (first.join().expect("first"), second.join().expect("second"))
    });
    assert_eq!((first, second), (Ok(true), Ok(true)));
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(settings_file(&home)).expect("read"))
            .expect("json");
    assert_eq!(
        (&after["a"], &after["b"]),
        (&serde_json::json!(1), &serde_json::json!(2))
    );
}

#[test]
fn mutate_should_leave_the_temp_file_of_the_node_hook_installer_alone() {
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"a":1}"#);
    home.write(".claude/settings.json.pixel-agents-tmp", "node is writing");
    assert_eq!(mutate(&home.text(), &mut set_key("b", 2.0)), Ok(true));
    assert_eq!(
        fs::read_to_string(tmp_file(&home)).expect("node tmp"),
        "node is writing"
    );
}

#[test]
fn backup_once_should_leave_no_backup_when_the_copy_fails() {
    let home = TempDir::new("settings");
    // A directory where the settings file should be: the backup is created, then the copy fails.
    fs::create_dir_all(settings_file(&home)).expect("dir");
    let path = settings_file(&home).to_string_lossy().into_owned();
    assert!(backup_once(&path).is_err());
    assert!(!backup_file(&home).exists());
}

#[cfg(unix)]
#[test]
fn backup_once_should_give_the_backup_the_mode_of_the_original() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = TempDir::new("settings");
    home.write(".claude/settings.json", r#"{"a":1}"#);
    fs::set_permissions(settings_file(&home), fs::Permissions::from_mode(0o640)).expect("chmod");
    let path = settings_file(&home).to_string_lossy().into_owned();
    backup_once(&path).expect("backup");
    let mode = fs::metadata(backup_file(&home))
        .expect("backup")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o640);
}
