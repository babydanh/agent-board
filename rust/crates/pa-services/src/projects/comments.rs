//! Port of `comments.ts`: an anchored diff comment goes only to a session attached to the
//! selected checkout, through its board folder (a board session) or the ledger (any other).

use serde_json::Value;

use crate::ledger::text::{js_len, path_key};

use super::error::ProjectError;
use super::replies::text;
use super::text::js_trim;
use super::tree::TreeNode;

const COMMENT_MAX_LENGTH: usize = 4_000;
const SNIPPET_MAX_LENGTH: usize = 1_200;

const INVALID: &str = "Nội dung nhận xét không hợp lệ.";
const TOO_LONG: &str = "Nhận xét quá dài.";
const UNKNOWN_CHECKOUT: &str = "Worktree này không có trong cây Project.";
const DETACHED: &str = "Phiên nhận xét không còn gắn với worktree này.";

/// Where a comment goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Delivery {
    /// A board session (through its folder's coordinator), else a ledger session.
    pub(crate) board: bool,
    pub(crate) session_id: String,
    pub(crate) text: String,
}

fn field<'a>(msg: &'a Value, key: &str) -> Result<&'a str, ProjectError> {
    // Node calls `.trim()`/`.slice()` on these: anything but a string fails as a plain error.
    text(msg, key).ok_or_else(|| ProjectError::plain("comment field is not a string"))
}

/// `Number.isSafeInteger(line) && line >= 1`.
fn line_of(msg: &Value) -> Option<i64> {
    let line = msg.get("line")?.as_f64()?;
    let safe = line.fract() == 0.0 && line.abs() <= 9_007_199_254_740_991.0 && line >= 1.0;
    #[expect(clippy::cast_possible_truncation, reason = "a safe integer")]
    safe.then_some(line as i64)
}

/// `sendProjectComment` before the tree is read: the comment's text, checked.
pub(crate) fn check_comment(msg: &Value) -> Result<String, ProjectError> {
    let content = js_trim(field(msg, "content")?);
    let snippet = super::text::js_cut(field(msg, "snippet")?, SNIPPET_MAX_LENGTH);
    let line = line_of(msg);
    let file = field(msg, "file")?;
    let Some(line) = line.filter(|_| !js_trim(file).is_empty() && !content.is_empty()) else {
        return Err(ProjectError::user(INVALID));
    };
    if js_len(content) > COMMENT_MAX_LENGTH || js_len(js_trim(&snippet)) > SNIPPET_MAX_LENGTH {
        return Err(ProjectError::user(TOO_LONG));
    }
    Ok(format_comment(file, line, &snippet, content))
}

/// `sendProjectComment` up to the delivery: the checked comment's recipient in the tree.
pub(crate) fn plan_comment(msg: &Value, nodes: &[TreeNode]) -> Result<Delivery, ProjectError> {
    let comment = check_comment(msg)?;
    let wanted = path_key(text(msg, "checkout").unwrap_or_default());
    let checkout = nodes
        .iter()
        .find(|node| {
            node.text("kind") == Some("checkout")
                && node
                    .text("path")
                    .is_some_and(|path| path_key(path) == wanted)
        })
        .ok_or_else(|| ProjectError::user(UNKNOWN_CHECKOUT))?;
    let session_id = text(msg, "receivingSessionId");
    let recipient = nodes
        .iter()
        .find(|node| {
            node.text("kind") == Some("session")
                && node.text("parentId") == checkout.text("id")
                && session_id.is_some()
                && node.text("sessionId") == session_id
        })
        .filter(|node| !is_ended(node))
        .ok_or_else(|| ProjectError::user(DETACHED))?;
    Ok(Delivery {
        board: recipient.text("agentKind") == Some("board")
            || recipient.text("engine") == Some("board"),
        session_id: session_id.unwrap_or_default().to_owned(),
        text: comment,
    })
}

/// `formatProjectComment`.
pub(crate) fn format_comment(file: &str, line: i64, snippet: &str, content: &str) -> String {
    format!("[Nhận xét trên diff] {file}:{line}\n{snippet}\nNhận xét: {content}")
}

fn is_ended(node: &TreeNode) -> bool {
    let state = node.text("state").unwrap_or_default().to_lowercase();
    matches!(state.as_str(), "ended" | "stopped" | "closed" | "exited")
}
