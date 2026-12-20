//! `handleCompanyCommand` and the family forwards for `--engine rust`
//! (`server/src/company/clientCommands.ts`, the F stubs of `server/src/rust`):
//! the [`Ingress`] of the front door once the company core runs.
//!
//! Scope: one [`Company`] per board process. Each command runs as its own
//! task, so a slow read never holds the socket's other messages; the replies
//! of one command go out in order.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use crate::company::core::{self, Env};
use crate::company::error::{Failure, ok};
use crate::company::family::{self, Families};
use crate::company::fields::{kind, object, request_id, text};
use crate::company::folder::Folder;
use crate::company::inflight::InFlight;
use crate::company::ledger::{self, Ledger};
use crate::company::p2::{self, HERDR_TYPES, USAGE_TYPES};
use crate::company::registry::Registry;
use crate::company::services::{Mirror, Services};
use crate::company::work::{SQUAD_TYPES, WORK_ITEM_TYPES, Work};
use crate::egress::CompanyViewMode;
use crate::ingress::{Ingress, Outbound, PendingIngress, SocketInfo};

const NO_FOLDER: &str = "Chưa mở workspace công ty nào.";
const CREATION_TYPES: [&str; 25] = [
    "companyChatNew",
    "companySessionResume",
    "companyPromptSubmit",
    "companyWorkItemCreate",
    "companyWorkItemAssign",
    "companyWorkItemFollowUp",
    "companyWorkItemMark",
    "companyWorkItemCancel",
    "companyWorkItemDependencies",
    "companyWorkItemJudge",
    "companyWorkItemCleanWorktree",
    "companyWorkItemCloudPush",
    "companyWorkItemCloudPull",
    "companyCloudIssueClose",
    "companySquadSettingsSet",
    "companySquadRequest",
    "companySquadApprove",
    "companySquadDismiss",
    "companySquadCancel",
    "companySquadRemove",
    "companySquadRetry",
    "companySquadReply",
    "companySquadClose",
    "companySquadClaudeCheck",
    "companyAgentRoleSet",
];
const LIBRARY_TYPES: [&str; 8] = [
    "librarySnapshotRequest",
    "libraryClaudeRoleSet",
    "librarySkillModeSet",
    "librarySkillPreviewRequest",
    "libraryStorageSearchRequest",
    "libraryWorkItemRestore",
    "libraryAccountLogin",
    "libraryMcpCheckRequest",
];

/// The company core of one board.
pub struct Company {
    /// The open folders.
    pub registry: Arc<Registry>,
    /// The ported slices, in process.
    pub services: Arc<Services>,
    /// `herdr`'s replica.
    pub herdr: Mirror,
    /// `reaper`'s replica.
    pub reaper: Mirror,
    /// The reaper's off switch, decided here as Node decides it.
    pub reaper_enabled: bool,
    /// `dist/` of the board.
    pub dist_dir: PathBuf,
    /// The work items and squads of the open folders.
    pub work: Arc<Work>,
    /// The fleet and projects families.
    pub families: Arc<Families>,
    /// The ledger family and its snapshot subscribers.
    pub ledger: Arc<Ledger>,
    sockets: Mutex<HashMap<String, Arc<dyn Outbound>>>,
    in_flight: InFlight,
    pending: PendingIngress,
    /// Folder list changes, run one at a time in arrival order (Node's registry queue).
    ordered: mpsc::UnboundedSender<(Map<String, Value>, Arc<dyn Outbound>)>,
}

/// Commands that change the folder list: the last one the user sent must win.
const ORDERED_TYPES: [&str; 3] = [
    "companyWorkspaceOpen",
    "companyFolderForget",
    "companyFolderName",
];

impl std::fmt::Debug for Company {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Company")
            .field("registry", &self.registry)
            .finish_non_exhaustive()
    }
}

/// The parts a [`Company`] is built from.
pub struct Parts {
    /// See [`Company::registry`].
    pub registry: Arc<Registry>,
    /// See [`Company::services`].
    pub services: Arc<Services>,
    /// See [`Company::herdr`].
    pub herdr: Mirror,
    /// See [`Company::reaper`].
    pub reaper: Mirror,
    /// See [`Company::reaper_enabled`].
    pub reaper_enabled: bool,
    /// See [`Company::dist_dir`].
    pub dist_dir: PathBuf,
    /// What answers every message the company core does not.
    pub pending: PendingIngress,
    /// See [`Company::work`].
    pub work: Arc<Work>,
    /// See [`Company::families`].
    pub families: Arc<Families>,
    /// See [`Company::ledger`].
    pub ledger: Arc<Ledger>,
}

fn reply_or_fail(out: &dyn Outbound, request_id: Option<&str>, result: Result<Value, Failure>) {
    out.reply(result.unwrap_or_else(|failure| failure.reply(request_id)));
}

impl Company {
    /// A company core over its parts.
    #[must_use]
    pub fn new(parts: Parts) -> Arc<Self> {
        let (ordered, mut queue) =
            mpsc::unbounded_channel::<(Map<String, Value>, Arc<dyn Outbound>)>();
        let company = Arc::new(Self {
            registry: parts.registry,
            services: parts.services,
            herdr: parts.herdr,
            reaper: parts.reaper,
            reaper_enabled: parts.reaper_enabled,
            dist_dir: parts.dist_dir,
            work: parts.work,
            families: parts.families,
            ledger: parts.ledger,
            sockets: Mutex::default(),
            in_flight: InFlight::default(),
            pending: parts.pending,
            ordered,
        });
        let worker = Arc::downgrade(&company);
        tokio::spawn(async move {
            while let Some((msg, out)) = queue.recv().await {
                let Some(company) = worker.upgrade() else {
                    return;
                };
                company.company(msg, out).await;
            }
        });
        company
    }

    fn env(&self) -> Env<'_> {
        Env {
            dist_dir: &self.dist_dir,
            home: self.registry.home(),
        }
    }

    /// The socket a family reply is addressed to.
    pub fn socket(&self, socket_id: &str) -> Option<Arc<dyn Outbound>> {
        self.sockets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(socket_id)
            .cloned()
    }

    /// `handleCompanyCommand` from the usage check on (privilege already checked).
    async fn company(self: Arc<Self>, msg: Map<String, Value>, out: Arc<dyn Outbound>) {
        let kind = kind(&msg).to_owned();
        let rid = request_id(&msg);
        let rid = rid.as_deref();
        if USAGE_TYPES.contains(&kind.as_str()) {
            return reply_or_fail(
                out.as_ref(),
                rid,
                p2::usage(&self.services, &kind, &msg, rid).await,
            );
        }
        if kind == "companySnapshotRequest" {
            out.reply(p2::herdr_roster(&self.herdr));
            out.reply(p2::reaper_status(&self.reaper, self.reaper_enabled));
            out.reply(
                json!({ "type": "companyWorkspaces", "workspaces": self.registry.entries() }),
            );
        }
        if HERDR_TYPES.contains(&kind.as_str()) {
            return reply_or_fail(
                out.as_ref(),
                rid,
                p2::herdr(&self.services, &kind, &msg, rid).await,
            );
        }
        let result = match kind.as_str() {
            "companyWorkspaceOpen" => self.open(&msg, rid).await,
            "companyFolderPick" => p2::pick_folder(&self.services, rid).await,
            "companyFolderForget" => self.forget(&msg, rid).await,
            "companyFolderName" => self.name(&msg, rid),
            "companyViewMode" => set_view_mode(&msg, rid, out.as_ref()),
            _ => return self.route_and_run(&kind, &msg, rid, out.as_ref()).await,
        };
        reply_or_fail(out.as_ref(), rid, result);
    }

    async fn open(&self, msg: &Map<String, Value>, rid: Option<&str>) -> Result<Value, Failure> {
        let path = text(msg, "path")
            .ok_or_else(|| Failure::new("invalid_request", "Cần đường dẫn thư mục để mở."))?;
        self.registry.open(path).await?;
        Ok(ok(rid))
    }

    async fn forget(&self, msg: &Map<String, Value>, rid: Option<&str>) -> Result<Value, Failure> {
        let path = text(msg, "path").filter(|p| !p.trim().is_empty());
        let path =
            path.ok_or_else(|| Failure::new("invalid_request", "Cần đường dẫn thư mục để gỡ."))?;
        self.registry.forget(path).await?;
        Ok(ok(rid))
    }

    fn name(&self, msg: &Map<String, Value>, rid: Option<&str>) -> Result<Value, Failure> {
        let (Some(path), Some(name)) = (text(msg, "path"), text(msg, "name")) else {
            return Err(Failure::new(
                "invalid_request",
                "Cần đường dẫn và tên thư mục.",
            ));
        };
        let canonical = p2::resolve_folder_path(path)?;
        self.registry
            .set_name(&canonical, (!name.trim().is_empty()).then_some(name))?;
        let mut reply = ok(rid);
        reply["workspacePath"] = json!(canonical);
        Ok(reply)
    }

    /// `routeAndRun`.
    async fn route_and_run(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        rid: Option<&str>,
        out: &dyn Outbound,
    ) {
        if kind == "companySnapshotRequest" {
            return self.answer_snapshot(msg, rid, out);
        }
        let folder = match self.resolve(kind, msg).await {
            Ok(Some(folder)) => folder,
            Ok(None) => {
                return out.reply(Failure::new("company_unavailable", NO_FOLDER).reply(rid));
            }
            Err(failure) => return out.reply(failure.reply(rid)),
        };
        if WORK_ITEM_TYPES.contains(&kind) {
            let result = self.work.work_item_command(kind, msg, rid, &folder).await;
            return reply_or_fail(out, rid, result);
        }
        if SQUAD_TYPES.contains(&kind) {
            let result = self.work.squad_command(kind, msg, rid, &folder).await;
            return reply_or_fail(out, rid, result);
        }
        match core::run(kind, msg, rid, &folder, self.env()).await {
            Ok(replies) => replies.into_iter().for_each(|reply| out.reply(reply)),
            Err(failure) => out.reply(failure.reply(rid)),
        }
    }

    /// `resolveServices`.
    async fn resolve(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
    ) -> Result<Option<Arc<Folder>>, Failure> {
        if let Some(workspace) = text(msg, "workspacePath") {
            return self.registry.ensure(workspace).await.map(Some);
        }
        if let Some(id) = routed_id(kind, msg) {
            return Ok(self
                .registry
                .folder_holding(id)
                .or_else(|| self.registry.active()));
        }
        if CREATION_TYPES.contains(&kind) {
            return Err(Failure::new(
                "workspace_required",
                "Chọn thư mục để thực hiện thao tác này.",
            ));
        }
        Ok(self.registry.active())
    }

    /// `answerSnapshotRequest`.
    fn answer_snapshot(&self, msg: &Map<String, Value>, rid: Option<&str>, out: &dyn Outbound) {
        let folders = if let Some(workspace) = text(msg, "workspacePath") {
            let Some(folder) = self.registry.folder_for(workspace) else {
                return out.reply(
                    Failure::new("workspace_not_open", "Thư mục này chưa được mở.").reply(rid),
                );
            };
            vec![folder]
        } else if out.company_view() == CompanyViewMode::All {
            self.registry.open_folders()
        } else {
            self.registry.active().into_iter().collect()
        };
        if folders.is_empty() {
            return out.reply(Failure::new("company_unavailable", NO_FOLDER).reply(rid));
        }
        for folder in folders {
            out.reply(core::snapshot_reply(&folder, rid));
            for reply in self.work.views(&folder) {
                out.reply(reply);
            }
        }
    }

    /// The library family (`rust/library.ts`): forwarded with the socket; replies come back routed.
    async fn library(self: Arc<Self>, socket: SocketInfo, msg: Map<String, Value>) {
        let params = json!({ "socketId": socket.socket_id, "privileged": true, "msg": msg });
        if let Err(error) = self
            .services
            .call("library.handle", params, Duration::from_secs(30))
            .await
        {
            eprintln!("[Pixel Agents] rust library.handle failed: {error}");
        }
    }

    fn reap_now(self: &Arc<Self>) {
        let company = Arc::clone(self);
        tokio::spawn(async move {
            if let Err(error) = company
                .services
                .call("reaper.reapNow", json!([]), Duration::from_secs(600))
                .await
            {
                eprintln!("[Pixel Agents] Browser reaper check failed: {error}");
            }
        });
    }
}

/// `setViewMode`.
fn set_view_mode(
    msg: &Map<String, Value>,
    rid: Option<&str>,
    out: &dyn Outbound,
) -> Result<Value, Failure> {
    let mode = match text(msg, "mode") {
        Some("all") => CompanyViewMode::All,
        Some("folder") => CompanyViewMode::Folder,
        _ => {
            return Err(Failure::new(
                "invalid_request",
                "Chế độ xem phải là all hoặc folder.",
            ));
        }
    };
    out.set_company_view(mode);
    Ok(ok(rid))
}

/// `routedIdOf`.
fn routed_id<'a>(kind: &str, msg: &'a Map<String, Value>) -> Option<&'a str> {
    match kind {
        "companyContractDecision" => text(msg, "contractId"),
        "companyPromptCancel" => text(msg, "promptId"),
        "companyQuestionAnswer" => object(msg, "answer").and_then(|a| text(a, "questionId")),
        "companyPromptSubmit" => object(msg, "prompt").and_then(|p| text(p, "targetSessionId")),
        "companySessionControl"
        | "companySessionRename"
        | "companySessionInfoRequest"
        | "companySessionLogRequest"
        | "terminalAttach"
        | "terminalInput"
        | "terminalResize"
        | "terminalDetach" => text(msg, "sessionId"),
        _ => None,
    }
    .filter(|id| !id.is_empty())
}

/// The front door's [`Ingress`] with the company core.
pub struct CompanyIngress(pub Arc<Company>);

impl Ingress for CompanyIngress {
    fn handle(&self, socket: &SocketInfo, msg: &Map<String, Value>, out: &Arc<dyn Outbound>) {
        let company = &self.0;
        let kind = kind(msg);
        let slice = family::slice_of(kind);
        // Read-only sockets get the refusals already ported, before anything else.
        if !socket.privileged
            || !(slice.is_some()
                || ledger::is_ledger_type(kind)
                || crate::ingress::is_company_type(kind)
                || LIBRARY_TYPES.contains(&kind)
                || kind == "browserReaperReapNow")
        {
            return company.pending.handle_on(socket, msg, out.as_ref());
        }
        if kind == "browserReaperReapNow" {
            return company.reap_now();
        }
        if kind == "companyViewMode" {
            // Synchronous, as Node's: a snapshot request sent right after must see the new mode.
            let rid = request_id(msg);
            return reply_or_fail(
                out.as_ref(),
                rid.as_deref(),
                set_view_mode(msg, rid.as_deref(), out.as_ref()),
            );
        }
        // Each request below runs on its own; the sender it holds counts against the cap.
        let Some(held) = company.in_flight.admit(&socket.socket_id, out) else {
            if let Some(reply) = crate::ingress::busy_failure(msg) {
                out.reply(reply);
            }
            return;
        };
        // Fleet and projects run in their slices (`fleetHandler`, `projects` stub).
        if let Some(slice) = slice {
            return company.families.handle(slice, socket, msg, out, held);
        }
        if ledger::is_ledger_type(kind) {
            return company.ledger.handle(msg.clone(), held);
        }
        if LIBRARY_TYPES.contains(&kind) {
            // Routed replies use the socket's own sender; the request holds the permit.
            company
                .sockets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(socket.socket_id.clone(), Arc::clone(out));
            let library = Arc::clone(company).library(socket.clone(), msg.clone());
            tokio::spawn(async move {
                library.await;
                drop(held);
            });
            return;
        }
        if ORDERED_TYPES.contains(&kind) {
            let _ = company.ordered.send((msg.clone(), held));
            return;
        }
        tokio::spawn(Arc::clone(company).company(msg.clone(), held));
    }

    fn socket_opened(&self, socket: &SocketInfo, out: &Arc<dyn Outbound>) {
        // Ledger snapshots reach privileged sockets only (`httpServer.ts` `ledger.subscribe`).
        if socket.privileged {
            self.0.ledger.subscribe(&socket.socket_id, out);
        }
    }

    fn socket_closed(&self, socket_id: &str) {
        let company = Arc::clone(&self.0);
        company.in_flight.forget(socket_id);
        company.families.socket_closed(socket_id);
        company.ledger.unsubscribe(socket_id);
        if company
            .sockets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(socket_id)
            .is_none()
        {
            return;
        }
        let params = json!({ "socketId": socket_id });
        tokio::spawn(async move {
            let _ = company
                .services
                .call("library.socketClosed", params, Duration::from_secs(10))
                .await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routed_ids_follow_node() {
        let msg = json!({ "answer": { "questionId": "q1" }, "sessionId": "s1" });
        let msg = msg.as_object().expect("object");
        assert_eq!(routed_id("companyQuestionAnswer", msg), Some("q1"));
        assert_eq!(routed_id("terminalAttach", msg), Some("s1"));
        assert_eq!(routed_id("companyChatNew", msg), None);
    }
}
