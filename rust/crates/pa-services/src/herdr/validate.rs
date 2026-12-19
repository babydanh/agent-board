//! Checks the link runs before contacting herdr, with `herdrLink.ts`'s limits
//! and messages, and the one PowerShell line a closed-pane wake types.

use serde_json::Value;

use super::error::HerdrError;
use super::sleep::ClosedSleepWake;

pub(crate) const HERDR_MAX_READ_LINES: u64 = 2000;
pub(crate) const HERDR_MAX_KEYS: usize = 16;
pub(crate) const HERDR_PROMPT_MAX_BYTES: usize = 32 * 1024;
/// Longest prompt a wake types into a sleeping pane, in UTF-16 units as JS counts.
const WAKE_PROMPT_MAX_CHARS: usize = 4_000;
const PANE_PART_MAX: usize = 64;
const AGENT_NAME_MAX: usize = 32;

/// The key names the board may send (`HerdrKey`).
const HERDR_KEYS: [&str; 14] = [
    "up",
    "down",
    "left",
    "right",
    "enter",
    "esc",
    "tab",
    "shift+tab",
    "ctrl+c",
    "1",
    "2",
    "3",
    "y",
    "n",
];

const INVALID_PANE_MESSAGE: &str = "Mã pane không hợp lệ.";
const INVALID_PROMPT_MESSAGE: &str = "Nội dung prompt không được để trống.";
const PROMPT_TOO_LARGE_MESSAGE: &str = "Nội dung prompt quá dài (tối đa 32 KiB).";
const INVALID_KEYS_MESSAGE: &str = "Danh sách phím không hợp lệ.";
const INVALID_LINES_MESSAGE: &str = "Số dòng cần đọc phải từ 1 đến 2000.";
const INVALID_AGENT_NAME_MESSAGE: &str = "Tên agent chỉ gồm chữ thường a-z, số, \"_\" hoặc \"-\", bắt đầu bằng chữ cái và tối đa 32 ký tự.";
const INVALID_WAKE_PROMPT_MESSAGE: &str = "Nội dung đánh thức không được để trống.";
const WAKE_PROMPT_TOO_LONG_MESSAGE: &str = "Nội dung đánh thức quá dài (tối đa 4000 ký tự).";
const WAKE_PROMPT_ONE_LINE_MESSAGE: &str =
    "Nội dung đánh thức chỉ được một dòng, không chứa ký tự điều khiển.";
const INVALID_CLI_MESSAGE: &str = "Đường dẫn CLI không hợp lệ.";

/// `isHerdrPaneId`: `<1-64 of [A-Za-z0-9_-]>:<1-64 of the same>`, keeping client text out of targets.
pub(crate) fn is_pane_id(value: &str) -> bool {
    let part = |text: &str| {
        (1..=PANE_PART_MAX).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    value
        .split_once(':')
        .is_some_and(|(left, right)| part(left) && part(right))
}

/// The pane id in a param, or the refusal a malformed (or non-string) one gets.
pub(crate) fn pane_id(value: Option<&Value>) -> Result<String, HerdrError> {
    value
        .and_then(Value::as_str)
        .filter(|text| is_pane_id(text))
        .map(str::to_owned)
        .ok_or_else(|| HerdrError::invalid(INVALID_PANE_MESSAGE))
}

/// `isHerdrKey`.
pub(crate) fn is_key(value: &str) -> bool {
    HERDR_KEYS.contains(&value)
}

/// 1 to 16 known key names.
pub(crate) fn keys(value: Option<&Value>) -> Result<Vec<String>, HerdrError> {
    let invalid = || HerdrError::invalid(INVALID_KEYS_MESSAGE);
    let list = value.and_then(Value::as_array).ok_or_else(invalid)?;
    if list.is_empty() || list.len() > HERDR_MAX_KEYS {
        return Err(invalid());
    }
    list.iter()
        .map(|key| {
            key.as_str()
                .filter(|name| is_key(name))
                .map(str::to_owned)
                .ok_or_else(invalid)
        })
        .collect()
}

/// A whole number of lines from 1 to 2000.
pub(crate) fn lines(value: Option<&Value>) -> Result<u64, HerdrError> {
    value
        .and_then(Value::as_u64)
        .filter(|lines| (1..=HERDR_MAX_READ_LINES).contains(lines))
        .ok_or_else(|| HerdrError::invalid(INVALID_LINES_MESSAGE))
}

/// `assertPrompt`: not blank, at most 32 KiB of UTF-8.
pub(crate) fn prompt(text: &str) -> Result<(), HerdrError> {
    if text.trim().is_empty() {
        return Err(HerdrError::invalid(INVALID_PROMPT_MESSAGE));
    }
    if text.len() > HERDR_PROMPT_MAX_BYTES {
        return Err(HerdrError::invalid(PROMPT_TOO_LARGE_MESSAGE));
    }
    Ok(())
}

/// `assertWakePrompt`: not blank, at most 4000 UTF-16 units, one line without control characters.
pub(crate) fn wake_prompt(text: &str) -> Result<(), HerdrError> {
    if text.trim().is_empty() {
        return Err(HerdrError::invalid(INVALID_WAKE_PROMPT_MESSAGE));
    }
    if text.encode_utf16().count() > WAKE_PROMPT_MAX_CHARS {
        return Err(HerdrError::invalid(WAKE_PROMPT_TOO_LONG_MESSAGE));
    }
    if text.chars().any(|c| c < '\u{20}' || c == '\u{7f}') {
        return Err(HerdrError::invalid(WAKE_PROMPT_ONE_LINE_MESSAGE));
    }
    Ok(())
}

/// herdr agent names: lowercase, starting with a letter, at most 32 characters.
pub(crate) fn agent_name(name: &str) -> Result<(), HerdrError> {
    let mut bytes = name.bytes();
    let first = bytes.next().is_some_and(|b| b.is_ascii_lowercase());
    let rest =
        bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if first && rest && name.len() <= AGENT_NAME_MAX {
        Ok(())
    } else {
        Err(HerdrError::invalid(INVALID_AGENT_NAME_MESSAGE))
    }
}

/// A CLI path is one line: no CR, LF or NUL.
pub(crate) fn cli_command(command: &str) -> Result<(), HerdrError> {
    if command.contains(['\r', '\n', '\0']) {
        return Err(HerdrError::invalid(INVALID_CLI_MESSAGE));
    }
    Ok(())
}

/// What PowerShell reads as a single quote: `'` and U+2018, U+2019, U+201A, U+201B.
const PS_SINGLE_QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'];

/// PowerShell single-quoted text: each single quote doubled as itself, which PowerShell
/// reads as that one character, so no quote can end the string.
pub(crate) fn ps_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for ch in text.chars() {
        if PS_SINGLE_QUOTES.contains(&ch) {
            quoted.push(ch);
        }
        quoted.push(ch);
    }
    quoted.push('\'');
    quoted
}

/// `closedWakeCommand`: the line a new tab runs to reopen a session whose pane the
/// sleep closed. Every value goes through `ps_quote`.
pub(crate) fn closed_wake_command(
    stub: &str,
    plan: &ClosedSleepWake,
    prompt: Option<&str>,
) -> String {
    let mut parts = vec![
        "&".to_owned(),
        ps_quote(stub),
        "-Agent".to_owned(),
        plan.agent.as_str().to_owned(),
        "-File".to_owned(),
        ps_quote(&plan.file),
        "-Ngay".to_owned(),
    ];
    if plan.fresh {
        parts.push("-Fresh".to_owned());
    }
    if let Some(prompt) = prompt {
        parts.push("-Prompt".to_owned());
        parts.push(ps_quote(prompt));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_herdr_pane_ids_should_pass() {
        assert!(is_pane_id("wA:p2"));
        assert!(!is_pane_id("wA:p2; rm -rf"));
        assert!(!is_pane_id("wA"));
        assert!(pane_id(Some(&Value::from(42))).is_err());
    }

    #[test]
    fn only_the_board_keys_should_pass() {
        assert!(is_key("ctrl+c"));
        assert!(is_key("y"));
        assert!(!is_key("ctrl+d"));
        assert!(!is_key("toString"));
    }

    #[test]
    fn agent_names_should_follow_herdr() {
        for bad in ["", "Reviewer", "2agent", "my agent", &"a".repeat(33), "bạn"] {
            assert!(agent_name(bad).is_err(), "{bad}");
        }
        assert!(agent_name("reviewer_2").is_ok());
    }

    #[test]
    fn a_wake_prompt_should_be_counted_in_utf16_units() {
        assert!(wake_prompt(&"😀".repeat(2001)).is_err());
        assert!(wake_prompt(&"😀".repeat(2000)).is_ok());
    }

    #[test]
    fn a_closed_wake_should_quote_every_value() {
        let plan = ClosedSleepWake {
            agent: super::super::sleep::SleepAgent::Claude,
            file: "C:/s/it's.jsonl".to_owned(),
            fresh: true,
            cwd: "C:/w".to_owned(),
            workspace_id: None,
        };
        assert_eq!(
            closed_wake_command("C:/stub.ps1", &plan, Some("đi 'nào'")),
            "& 'C:/stub.ps1' -Agent claude -File 'C:/s/it''s.jsonl' -Ngay -Fresh -Prompt 'đi ''nào'''"
        );
    }

    #[test]
    fn ps_quote_should_double_every_powershell_single_quote() {
        let quotes = "'\u{2018}\u{2019}\u{201a}\u{201b}";
        assert_eq!(
            ps_quote(&format!("x{quotes}; calc")),
            "'x''\u{2018}\u{2018}\u{2019}\u{2019}\u{201a}\u{201a}\u{201b}\u{201b}; calc'"
        );
    }
}
