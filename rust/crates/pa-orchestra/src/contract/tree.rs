//! The branches of a project's repository as a tree, with the files they change.
#![expect(missing_docs, reason = "documented in core/src/orchestra.ts")]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfFile {
    pub folder: String,
    /// The branch's name, as the graph gave it.
    pub branch: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    /// Changed in the worktree and not committed.
    pub uncommitted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    /// The branch, or the short commit of a detached worktree.
    pub name: String,
    /// The branch it grew from; none for the base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    pub detached: bool,
    pub ahead: u32,
    pub behind: u32,
    /// Everything it has is in the base.
    pub merged: bool,
    pub files: Vec<File>,
    /// Files left out.
    pub more: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graph {
    pub base: String,
    pub branches: Vec<Branch>,
    /// Branches left out.
    pub more: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diff {
    pub diff: String,
    pub cut: bool,
}
