//! The features' part of the wire, a mirror of `OrchestraRequests` and `OrchestraTopics` in
//! `core/src/orchestra.ts`: one file per feature, samples in `contract/orchestra/features`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod accounts;
pub mod changes;
pub mod defaults;
pub mod desk;
pub mod desktop;
pub mod engines;
pub mod habit;
pub mod history;
pub mod library;
pub mod machines;
pub mod notes;
pub mod route;
pub mod routine;
pub mod sessions;
pub mod share;
pub mod terminal;
pub mod tidy;
pub mod tools;
pub mod trace;
pub mod tree;
pub mod usage;
pub mod voice;

/// A frame of a client for a feature. The commands of [`crate::wire::Command`] are not among them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// Named by the answer.
    pub command_id: String,
    /// `<feature>.<verb>`.
    #[serde(rename = "type")]
    pub name: String,
    /// What the request takes.
    pub params: Value,
}

/// `open`: follows a topic. Its `command_id` names it in every `push`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    /// Named by the answer, the pushes and `close`.
    pub command_id: String,
    /// `<feature>` or `<feature>.<topic>`.
    pub topic: String,
    /// What the topic takes.
    pub params: Value,
}

/// `close`: stops following.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Close {
    /// Named by the answer.
    pub command_id: String,
    /// The `command_id` of the `open`.
    pub open: String,
}

/// `upload`: the next bytes of an upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    /// Named by the answer.
    pub command_id: String,
    /// The page's name for the whole upload.
    pub upload_id: String,
    /// Base64.
    pub data: String,
}

/// The params of what takes none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoParams {}

/// A page of a list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    /// The items.
    pub items: Vec<T>,
    /// Asks for the next page; absent at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// Who a line of a past conversation is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PastKind {
    /// The user.
    User,
    /// The program.
    Text,
    /// A tool call.
    Tool,
    /// A tool's output.
    Result,
}

/// A line of a conversation that is not in the page's own chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastLine {
    /// When it was said, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// Who it is from.
    pub kind: PastKind,
    /// The text.
    pub text: String,
}
