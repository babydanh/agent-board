//! The work items a folder's squad reaches in process (task 3.8, design §12b.3 slice 9): Node's
//! `SquadWorkItems` (`squadService.ts`) over the folder's live instance. The squad never holds a
//! lock of its own while the work items call it: they only queue events and read a leaf set.

use std::collections::HashSet;
use std::sync::Arc;

use pa_protocol::messages::{CompanyWorkItemsMessage, WorkItem};
use pa_rpc::{BoxFuture, RpcError};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::instance::Instance;
use super::real_ports::WorkItemsEvent;
use super::{WorkItems, company};

/// The work items' state as the squad reads it.
#[derive(Debug, Clone)]
pub(crate) struct WorkItemsView {
    /// What the board receives: the open items, settings, repos, agents and roles.
    pub message: CompanyWorkItemsMessage,
    /// The archived items.
    pub archived: Vec<WorkItem>,
}

/// One coordinator session, as the squad's team reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SquadSession {
    pub id: String,
    pub code: String,
    pub name: String,
    pub status: String,
}

/// One folder's work items, for the squad of the same folder and Node generation.
#[derive(Clone)]
pub(crate) struct SquadLink {
    instance: Arc<Instance>,
}

impl WorkItems {
    /// The live work items of `dir` for `generation`, if any.
    pub(crate) fn squad_link(&self, dir: &str, generation: u64) -> Option<SquadLink> {
        self.live(dir, generation)
            .filter(|instance| !instance.is_disposed())
            .map(|instance| SquadLink { instance })
    }
}

impl SquadLink {
    /// The state now; `None` only if the service's state cannot be read back (never in practice).
    pub(crate) fn view(&self) -> Option<WorkItemsView> {
        let mut state = self.instance.state();
        // The board message carries its `type` tag; the typed message has no such field.
        if let Some(message) = state["message"].as_object_mut() {
            message.remove("type");
        }
        let message = serde_json::from_value(state["message"].take()).ok()?;
        let archived = serde_json::from_value(state["archived"].clone()).unwrap_or_default();
        Some(WorkItemsView { message, archived })
    }

    /// `createWorkItems(drafts, {squadRunId})`: the new items' ids. Its synchronous part runs in
    /// this call, as Node's does before its first await.
    pub(crate) fn create_work_items(
        &self,
        drafts: Value,
        squad_run_id: &str,
    ) -> BoxFuture<Result<Value, RpcError>> {
        if self.instance.is_disposed() {
            return Box::pin(async {
                Err(company(
                    "work_items_disposed",
                    "Việc của thư mục này đã đóng.",
                ))
            });
        }
        let args = vec![drafts, json!({ "squadRunId": squad_run_id })];
        let answer = Arc::clone(&self.instance).command("createWorkItems", args);
        Box::pin(async move { answer.await.map(|answer| answer["result"].clone()) })
    }

    /// Applies the work items' replica a squad call carried (one RR per folder, §12b.2).
    pub(crate) fn apply_replica(&self, replica: &Value) {
        self.instance.apply_replica(replica);
    }

    /// The coordinator's sessions, from the replica.
    pub(crate) fn sessions(&self) -> Vec<SquadSession> {
        self.instance
            .squad_sessions()
            .into_iter()
            .map(|(id, code, name, status)| SquadSession {
                id,
                code,
                name,
                status,
            })
            .collect()
    }

    /// Changes and settles from now on.
    pub(crate) fn subscribe(&self) -> mpsc::UnboundedReceiver<WorkItemsEvent> {
        self.instance.squad_subscribe()
    }

    /// The squad's compact proposals, which the work items read when they dispatch.
    pub(crate) fn set_compact_proposals(&self, ids: HashSet<String>) {
        self.instance.set_squad_compact(ids);
    }
}
