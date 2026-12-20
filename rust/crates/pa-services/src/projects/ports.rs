//! What the projects engine needs from Node and how it answers (task 3.6, design §12b.2): the
//! reverse replica (RR) Node keeps fresh, the reverse calls (B) that run on a folder's company
//! coordinator or work items, and the ordered reply sink of one `projects.handle` call (F).
//!
//! The engine (`engine.rs`) is written against these; `service.rs` implements them over the RPC
//! pipe (keys, resend after a pipe drop, the replica applied before an answer is returned).

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::error::ProjectError;
use super::tree::{AgentReplica, Fut};

/// A board folder as Node lists it (`company.entries()`), open or not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ReplicaFolder {
    pub(crate) path: String,
    pub(crate) open: bool,
}

/// The reverse replica's body (`ReplicaBody` in `server/src/rust/projects.ts`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct NodeReplica {
    pub(crate) folders: Vec<ReplicaFolder>,
    pub(crate) agents: Vec<AgentReplica>,
    /// [native (omp) session id, board session id] of every open folder, folders in order.
    pub(crate) natives: Vec<(String, String)>,
    /// The Node process's pid: the host's child, so not among the host's ancestors, and never
    /// a session a stop may kill (`selfPid` of `sessionStop.ts`).
    pub(crate) node_pid: Option<i64>,
}

impl NodeReplica {
    /// The board session an open folder runs for a native session (`boardSessionFor`).
    pub(crate) fn board_session_for(&self, native_session_id: &str) -> Option<String> {
        self.natives
            .iter()
            .find(|(native, _)| native == native_session_id)
            .map(|(_, board)| board.clone())
    }
}

/// One open folder's squad settings (`workItems.currentSettings()`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct FolderSettings {
    pub(crate) folder: String,
    pub(crate) settings: Value,
}

/// What the engine asks Node for. Every changing call runs once on Node however often the pipe
/// drops (the implementation keys and resends it); its answer comes back with the replica already
/// applied, so a read right after it sees what the call changed (TC-RR-ORDER-01).
pub(crate) trait NodePorts: Send + Sync {
    /// The replica last applied (never older than an answer already returned).
    fn replica(&self) -> Arc<NodeReplica>;
    /// `openChat` of `newSessionRuntime.ts`: a new chat in `folder`; the board session id.
    fn open_chat<'a>(
        &'a self,
        folder: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<String, ProjectError>>;
    /// `reopenBoardChat`: the folder and board session that took the prompt, or `None`.
    fn reopen_board_chat<'a>(
        &'a self,
        native_session_id: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<Option<ReopenedChat>, ProjectError>>;
    /// A prompt to a board session (`comments.ts` `sendToBoardSession`); a session no open folder
    /// holds fails with the user refusal `Phiên này không còn trên board.`.
    fn send_board_prompt<'a>(
        &'a self,
        session_id: &'a str,
        text: &'a str,
    ) -> Fut<'a, Result<(), ProjectError>>;
    /// Every open folder's current squad settings.
    fn folder_settings(&self) -> Fut<'_, Result<Vec<FolderSettings>, ProjectError>>;
    /// Applies squad settings to an open folder (`workItems.setSettings`); a closed one is skipped.
    fn apply_settings<'a>(
        &'a self,
        folder: &'a str,
        settings: &'a Value,
    ) -> Fut<'a, Result<(), ProjectError>>;
}

/// `reopenBoardChat`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReopenedChat {
    pub(crate) folder: String,
    pub(crate) session_id: String,
}

/// Where one request's replies go, in the order they are sent (one lossless queue per call).
pub(crate) trait ReplySink: Send + Sync {
    fn send(&self, message: Value);
}
