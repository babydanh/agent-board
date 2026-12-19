//! Ledger commands (`commands.ts`): send a message to a session through
//! `who.py send`, and read one file's diff from a checkout the board shows.
//! Inputs are checked before any process starts.

use serde::Serialize;

use super::constants::{
    DEV_NULL, DIFF_MAX_BYTES, DIFF_TIMEOUT, PATH_MAX, REASON_BAD_SESSION, REASON_DIFF_EMPTY,
    REASON_DIFF_FAILED, REASON_DIFF_TIMEOUT, REASON_EMPTY_TEXT, REASON_PATH_INVALID,
    REASON_SEND_FAILED, REASON_SEND_TIMEOUT, REASON_TEXT_NUL, REASON_TEXT_TOO_LONG,
    REASON_WORKTREE_UNKNOWN, SEND_OUTPUT_MAX_BYTES, SEND_REASON_MAX, SEND_TEXT_MAX, SEND_TIMEOUT,
    SHORT_ID_LENGTH,
};
use super::git::Git;
use super::process::{RunOptions, run};
use super::text::{js_len, js_prefix, js_trim, path_key};
use pa_protocol::messages::LedgerWorktree;

/// `SendOutcome`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SendOutcome {
    pub(crate) ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) delivered: Option<Vec<String>>,
}

/// `FileDiffOutcome`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct DiffOutcome {
    pub(crate) ok: bool,
    pub(crate) diff: String,
    pub(crate) truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
}

fn refused_send(reason: &str) -> SendOutcome {
    SendOutcome {
        ok: false,
        reason: Some(reason.to_owned()),
        delivered: None,
    }
}

fn refused_diff(reason: &str) -> DiffOutcome {
    DiffOutcome {
        ok: false,
        diff: String::new(),
        truncated: false,
        reason: Some(reason.to_owned()),
    }
}

/// `^[A-Za-z0-9._:-]{1,128}$`.
pub(crate) fn valid_session_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-'))
}

/// The checked text to send, or why it cannot be sent.
pub(crate) fn send_text(session_id: &str, raw: &str) -> Result<String, &'static str> {
    if !valid_session_id(session_id) {
        return Err(REASON_BAD_SESSION);
    }
    let text = js_trim(raw);
    if text.is_empty() {
        return Err(REASON_EMPTY_TEXT);
    }
    if text.contains('\0') {
        return Err(REASON_TEXT_NUL);
    }
    if js_len(text) > SEND_TEXT_MAX {
        return Err(REASON_TEXT_TOO_LONG);
    }
    Ok(text.to_owned())
}

/// Sends `text` to one session: `python who.py send <id> <text>` with `LANE_SESSION=user`.
pub(crate) async fn send_message(who: &[String], session_id: &str, raw: &str) -> SendOutcome {
    let text = match send_text(session_id, raw) {
        Ok(text) => text,
        Err(reason) => return refused_send(reason),
    };
    let args = ["send".to_owned(), session_id.to_owned(), text];
    let options = RunOptions {
        cwd: None,
        timeout: SEND_TIMEOUT,
        ok_codes: &[0],
        max_bytes: SEND_OUTPUT_MAX_BYTES,
        env: &[("LANE_SESSION", "user")],
    };
    let result = run(who, &args, &options).await;
    if result.timed_out {
        return refused_send(REASON_SEND_TIMEOUT);
    }
    if !result.ok {
        let stderr = js_prefix(js_trim(&result.stderr), SEND_REASON_MAX);
        return refused_send(if stderr.is_empty() {
            REASON_SEND_FAILED
        } else {
            &stderr
        });
    }
    let short = session_id.len().saturating_sub(SHORT_ID_LENGTH);
    SendOutcome {
        ok: true,
        reason: None,
        delivered: Some(vec![session_id[short..].to_owned()]),
    }
}

/// A path that stays inside its checkout: relative, no drive, no `..`.
fn safe_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    !(path.is_empty()
        || js_len(path) > PATH_MAX
        || path.contains('\0')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || path.starts_with(['/', '\\'])
        || path.split(['/', '\\']).any(|part| part == ".."))
}

/// The diff of one file against HEAD in a checkout the latest view lists. Untracked files
/// diff against /dev/null, since `git diff HEAD` does not show them.
pub(crate) async fn file_diff(
    git: &Git,
    worktree: &str,
    path: &str,
    known: &[LedgerWorktree],
) -> DiffOutcome {
    let key = path_key(worktree);
    let Some(found) = known.iter().find(|entry| path_key(&entry.path) == key) else {
        return refused_diff(REASON_WORKTREE_UNKNOWN);
    };
    if !safe_path(path) {
        return refused_diff(REASON_PATH_INVALID);
    }
    let file_key = path_key(path);
    let untracked = found
        .dirty_files
        .iter()
        .any(|file| file.status == "??" && path_key(&file.path) == file_key);
    let args: Vec<&str> = if untracked {
        vec![
            "diff",
            "--no-index",
            "--no-color",
            "--no-ext-diff",
            "--",
            DEV_NULL,
            path,
        ]
    } else {
        vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "HEAD",
            "--",
            path,
        ]
    };
    let options = RunOptions {
        cwd: None,
        timeout: DIFF_TIMEOUT,
        // `git diff --no-index` exits 1 when the files differ, which is the normal case.
        ok_codes: if untracked { &[0, 1] } else { &[0] },
        max_bytes: DIFF_MAX_BYTES,
        env: &[],
    };
    let result = git.run(&found.path, &args, &options).await;
    if result.timed_out {
        return refused_diff(REASON_DIFF_TIMEOUT);
    }
    if !result.ok {
        return refused_diff(REASON_DIFF_FAILED);
    }
    if result.stdout.is_empty() && !result.truncated {
        return DiffOutcome {
            ok: true,
            diff: String::new(),
            truncated: false,
            reason: Some(REASON_DIFF_EMPTY.to_owned()),
        };
    }
    DiffOutcome {
        ok: true,
        diff: result.stdout,
        truncated: result.truncated,
        reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_session_id_should_be_refused() {
        assert_eq!(send_text("bad id", "hi"), Err(REASON_BAD_SESSION));
    }

    #[test]
    fn text_should_be_trimmed() {
        assert_eq!(send_text("s-1", "  hi  "), Ok("hi".to_owned()));
    }

    #[test]
    fn blank_text_should_be_refused() {
        assert_eq!(send_text("s-1", "   "), Err(REASON_EMPTY_TEXT));
    }

    #[test]
    fn a_parent_path_should_be_unsafe() {
        assert!(!safe_path("src/../../etc"));
    }

    #[test]
    fn a_drive_path_should_be_unsafe() {
        assert!(!safe_path("C:x"));
    }

    #[test]
    fn a_relative_path_should_be_safe() {
        assert!(safe_path("src/a.ts"));
    }
}
