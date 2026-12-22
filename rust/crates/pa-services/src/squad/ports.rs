//! What the squad service reaches outside itself: the port of Node's `SquadPorts`
//! (`squadService.ts`). `real_ports` serves them from the folder's work items in process, the herdr
//! link, the squad file and Node's leader runner (a reverse call); the tests serve them from fakes.

use std::collections::HashSet;

use pa_domain::company::squad::model::{ParsedSquadFile, SquadFile, SquadMember};
use pa_rpc::BoxFuture;
use serde_json::Value;
use tokio::sync::watch;

use crate::work_items::WorkItemsView;

/// A work items call that failed, as the error Node's caller would have caught.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortError {
    /// The `CompanyError` code, when there is one.
    pub code: Option<String>,
    pub message: String,
}

/// Why a leader turn gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LeaderFailure {
    /// Node's `SquadLeaderError`: the user reads its message as it is.
    Shown(String),
    /// Any other failure, by its message.
    Other(String),
    /// The pipe dropped and the folder closed before Node answered: nothing to act on.
    Unknown,
}

/// One leader turn as the port runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeaderTurn {
    /// The turn's key: a turn sent again after a pipe drop joins the first one in Node.
    pub key: String,
    pub run_id: String,
    /// When the turn started, which Node's live updates carry.
    pub started_at: String,
    pub prompt: String,
}

/// Node's `AbortSignal` for a leader turn: the service aborts, the port listens.
#[derive(Debug, Clone)]
pub(crate) struct Abort(watch::Sender<bool>);

impl Default for Abort {
    fn default() -> Self {
        Self(watch::Sender::new(false))
    }
}

impl Abort {
    pub(crate) fn abort(&self) {
        self.0.send_replace(true);
    }

    /// Resolves once aborted.
    pub(crate) async fn aborted(&self) {
        let mut seen = self.0.subscribe();
        let _ = seen.wait_for(|aborted| *aborted).await;
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

/// Everything the squad service reaches outside itself (`SquadPorts`).
pub(crate) trait SquadPorts: Send + Sync {
    /// The folder's work items now (`workItems.snapshot()` with the archived items).
    fn work_items(&self) -> WorkItemsView;
    /// `workItems.createWorkItems(drafts, {squadRunId})`; its synchronous part runs in this call.
    /// The error is the message Node's caller reads.
    fn create_work_items(
        &self,
        drafts: Value,
        squad_run_id: &str,
    ) -> BoxFuture<Result<Vec<String>, PortError>>;
    /// The team as the leader sees it when a turn starts.
    fn members(&self, view: &WorkItemsView) -> Vec<SquadMember>;
    /// One leader turn: the prompt in, the final text out.
    fn leader(&self, turn: LeaderTurn, abort: Abort) -> BoxFuture<Result<String, LeaderFailure>>;
    fn load(&self) -> BoxFuture<Result<ParsedSquadFile, String>>;
    fn save(&self, file: SquadFile) -> BoxFuture<Result<(), String>>;
    /// A `companySquad` message, numbered by the service.
    fn publish_state(&self, version: u64, message: Value);
    /// A `companySquadLive` message, in order with the state messages.
    fn publish_live(&self, message: Value);
    /// The proposals of compact runs, which the work items read when they dispatch.
    fn set_compact_proposals(&self, ids: HashSet<String>);
    fn now(&self) -> i64;
    fn new_id(&self) -> String;
}
