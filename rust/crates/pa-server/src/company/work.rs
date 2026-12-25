//! The work items and squad of each open folder under `--engine rust` (Node's
//! `startWorkItems`/`startSquad` wiring in `workspaceCompanyHost.ts` and the
//! `workItemCommand`/`squadCommand` families of `clientCommands.ts`).
//!
//! The slices themselves run in process (`pa-services` `workItems`, `squad`); this
//! module plays the part the Node stubs play: it starts and closes a folder's instances, keeps
//! the newest state each one published, carries the coordinator replica and answers the
//! reverse calls. Scope: one [`Work`] per board process; one entry per open folder
//! (keyed by its namespace directory), in open order.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_domain::company::work_items::graph::is_work_item_priority;
use pa_domain::company::work_items::model::is_work_item_assignee;
use pa_domain::company::work_items::settings::is_squad_settings;
use pa_rpc::RpcError;
use serde_json::{Map, Value, json};

use crate::company::error::{Failure, ok};
use crate::company::fields::text;
use crate::company::folder::Folder;
use crate::company::registry::Broadcast;
use crate::company::services::Services;
use crate::company::turns::{TurnInput, Turns, Who};

/// Every type the work items family answers (`workItemCommand`).
pub const WORK_ITEM_TYPES: [&str; 14] = [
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
    "companySquadClaudeCheck",
    "companyAgentRoleSet",
];

/// Every type the squad family answers (`squadCommand`).
pub const SQUAD_TYPES: [&str; 8] = [
    "companySquadRequest",
    "companySquadApprove",
    "companySquadDismiss",
    "companySquadCancel",
    "companySquadRemove",
    "companySquadRetry",
    "companySquadReply",
    "companySquadClose",
];

/// `ITEM_ROLES` of `workItemModel.ts`: every company role but the director.
const ITEM_ROLES: [&str; 5] = ["advisor", "worker", "qa", "judge", "chat"];

/// A start waits this long (Node: twice `CLOSE_WAIT` plus a margin).
const START_WAIT: Duration = Duration::from_secs(35);
/// A dispose waits this long for the folder's last save.
const CLOSE_WAIT: Duration = Duration::from_secs(15);

/// One RR version counter per board process, never reset (design §12b.2 RR item 1).
static REPLICA_VERSION: AtomicU64 = AtomicU64::new(0);

/// The `callId`s Rust sends to `projects.prepareWorktree`: the projects slice runs a call id
/// once and remembers it for the whole board, while the work items' keys restart in each
/// folder, so each (folder, key) gets its own UUID (Node mints one per call,
/// `rust/projects.ts:343`) and a key sent again reuses it. Scope: one per [`Work`]; a
/// folder's ids go when it closes, so a reopened folder never reuses them.
#[derive(Default)]
struct PrepareIds(Mutex<std::collections::HashMap<(String, String), String>>);

impl PrepareIds {
    fn id_for(&self, dir: &str, key: &str) -> std::io::Result<String> {
        if key.is_empty() {
            return crate::discovery::random_uuid();
        }
        let mut ids = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = (dir.to_owned(), key.to_owned());
        if let Some(id) = ids.get(&slot) {
            return Ok(id.clone());
        }
        let id = crate::discovery::random_uuid()?;
        ids.insert(slot, id.clone());
        Ok(id)
    }

    fn forget(&self, dir: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(folder, _), _| folder != dir);
    }
}

/// One open folder's instances.
struct Entry {
    folder: Arc<Folder>,
    dir: String,
    /// `{version, message, archived, settings}` from `workItems`.
    items: Option<Value>,
    /// `{version, message}` from `squad`.
    squad: Option<Value>,
}

/// A leader turn streaming live lines: its folder and the fields of `companySquadLive`.
struct LiveTurn {
    workspace_path: String,
    run_id: String,
    started_at: Value,
}

/// The work items and squads of the open folders.
pub struct Work {
    services: Arc<Services>,
    broadcast: Broadcast,
    entries: Mutex<Vec<Entry>>,
    turns: Arc<Turns>,
    dist_dir: std::path::PathBuf,
    /// The host's model roles, read once per board (Node reads them per folder host).
    models: tokio::sync::OnceCell<pa_domain::company::state::CompanyModelResolution>,
    /// Runners turn id -> the squad run its live lines belong to.
    live_turns: Mutex<std::collections::HashMap<String, LiveTurn>>,
    prepare_ids: PrepareIds,
    /// The squad reverse calls' answers by key (`once`).
    answers: crate::company::answers::Answers,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

/// A slice's error as Node's `fail(send, requestId, codeOf(err), messageOf(err))`.
#[must_use]
pub fn failure_of(error: RpcError) -> Failure {
    match error {
        RpcError::Service { code, message, .. } => Failure {
            code: code.unwrap_or_else(|| "company_command_failed".to_owned()),
            message: Some(message),
        },
        other => Failure::new("company_command_failed", other.to_string()),
    }
}

fn newer(current: Option<&Value>, state: &Value) -> bool {
    let version = |v: &Value| v["version"].as_i64().unwrap_or(i64::MIN);
    current.is_none_or(|known| version(state) > version(known))
}

/// The coordinator's sessions as the work items read them (`readReplica` of `rust/workItems.ts`).
fn replica_sessions(folder: &Folder) -> Vec<Value> {
    let snapshot = folder.snapshot();
    snapshot["sessions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|session| {
            let mut out = json!({
                "id": session["id"], "code": session["code"], "name": session["name"],
                "status": session["status"], "role": session["role"],
            });
            if let Some(cwd) = session.get("cwd").filter(|v| v.is_string()) {
                out["cwd"] = cwd.clone();
            }
            if let Some(file) = folder.session_file(session["id"].as_str().unwrap_or("")) {
                out["sessionFile"] = json!(file);
            }
            out
        })
        .collect()
}

/// The squad runs of the folder's items that a compact squad proposed (sorted, as Node sorts them).
fn compact_proposals(items: Option<&Value>, squad: Option<&Value>) -> Vec<String> {
    let mut runs: Vec<String> = Vec::new();
    if let Some(items) = items {
        for list in [&items["message"]["items"], &items["archived"]] {
            for item in list.as_array().into_iter().flatten() {
                if let Some(id) = item["squadRunId"].as_str() {
                    runs.push(id.to_owned());
                }
            }
        }
    }
    let compact: Vec<&Value> = squad
        .and_then(|s| s["message"]["runs"].as_array())
        .into_iter()
        .flatten()
        .filter(|run| run["compact"] == json!(true))
        .collect();
    let mut out: Vec<String> = runs
        .into_iter()
        .filter(|id| {
            compact.iter().any(|run| {
                run["proposalIds"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|p| p.as_str() == Some(id)))
            })
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

impl Work {
    /// The family over the in-process slices.
    #[must_use]
    pub fn new(
        services: Arc<Services>,
        broadcast: Broadcast,
        dist_dir: std::path::PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            services,
            broadcast,
            entries: Mutex::default(),
            turns: Arc::default(),
            dist_dir,
            models: tokio::sync::OnceCell::new(),
            live_turns: Mutex::default(),
            prepare_ids: PrepareIds::default(),
            answers: crate::company::answers::Answers::default(),
        })
    }

    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A fresh replica of `dir`'s coordinator (`fresh(readReplica(folder))`).
    #[must_use]
    pub fn replica(&self, dir: &str) -> Value {
        let (folder, compact) = {
            let entries = self.entries();
            let Some(entry) = entries.iter().find(|e| e.dir == dir) else {
                return Value::Null;
            };
            (
                Arc::clone(&entry.folder),
                compact_proposals(entry.items.as_ref(), entry.squad.as_ref()),
            )
        };
        let version = REPLICA_VERSION.fetch_add(1, Ordering::Relaxed) + 1;
        json!({ "version": version, "sessions": replica_sessions(&folder), "compactProposals": compact })
    }

    /// Applies a `workItems.state` when newer, then publishes its message.
    pub fn apply_items(&self, dir: &str, state: &Value) {
        let message = {
            let mut entries = self.entries();
            let Some(entry) = entries.iter_mut().find(|e| e.dir == dir) else {
                return;
            };
            if !newer(entry.items.as_ref(), state) {
                return;
            }
            let mut state = state.clone();
            // An unchanged archive is not sent again: the one held stays.
            if let (None, Some(held)) = (state.get("archived"), &entry.items) {
                state["archived"] = held["archived"].clone();
            }
            let message = state["message"].clone();
            entry.items = Some(state);
            message
        };
        (self.broadcast)(&message);
    }

    /// Applies a `squad.state` when newer, then publishes its message.
    pub fn apply_squad(&self, dir: &str, state: &Value) {
        let message = {
            let mut entries = self.entries();
            let Some(entry) = entries.iter_mut().find(|e| e.dir == dir) else {
                return;
            };
            if !newer(entry.squad.as_ref(), state) {
                return;
            }
            entry.squad = Some(state.clone());
            state["message"].clone()
        };
        (self.broadcast)(&message);
    }

    /// Publishes a squad live line of an open folder (a closed one shows nothing more).
    pub fn publish_live(&self, dir: &str, message: &Value) {
        if self.entries().iter().any(|e| e.dir == dir) {
            (self.broadcast)(message);
        }
    }

    /// The open folder of `dir`.
    #[must_use]
    pub fn folder(&self, dir: &str) -> Option<Arc<Folder>> {
        self.entries()
            .iter()
            .find(|e| e.dir == dir)
            .map(|e| Arc::clone(&e.folder))
    }

    /// The folder's current settings (`currentSettings`), default before the first state.
    #[must_use]
    pub fn settings(&self, dir: &str) -> Value {
        self.entries()
            .iter()
            .find(|e| e.dir == dir)
            .and_then(|e| e.items.as_ref().map(|s| s["settings"].clone()))
            .unwrap_or(Value::Null)
    }

    /// `projects.folderSettings`: each open folder's squad settings, in open order.
    #[must_use]
    pub fn folder_settings(&self) -> Vec<Value> {
        self.entries()
            .iter()
            .filter_map(|e| {
                let settings = e.items.as_ref()?.get("settings")?.clone();
                Some(json!({ "folder": e.folder.path, "settings": settings }))
            })
            .collect()
    }

    /// `projects.applySettings`: the folder's work items take `settings`; a folder not open is skipped.
    ///
    /// # Errors
    /// The slice's refusal.
    pub async fn apply_settings(
        &self,
        folder: &str,
        settings: Value,
        key: &str,
    ) -> Result<(), RpcError> {
        let dir = self
            .entries()
            .iter()
            .find(|e| e.folder.path == folder)
            .map(|e| e.dir.clone());
        let Some(dir) = dir else { return Ok(()) };
        let request_id = if key.is_empty() {
            crate::discovery::random_uuid()
                .map_err(|e| RpcError::service("Error", None, e.to_string()))?
        } else {
            key.to_owned()
        };
        let command = json!({ "requestId": request_id, "settings": settings });
        self.member("workItems", &dir, "setSettings", vec![command])
            .await
            .map(|_| ())
    }

    /// Starts the folder's work items, then its squad (Node's host order).
    ///
    /// # Errors
    /// The slice's refusal; both instances are closed again then.
    pub async fn start(&self, folder: &Arc<Folder>) -> Result<(), Failure> {
        let dir = folder.namespace_dir();
        {
            let mut entries = self.entries();
            if entries.iter().any(|e| e.dir == dir) {
                return Ok(());
            }
            entries.push(Entry {
                folder: Arc::clone(folder),
                dir: dir.clone(),
                items: None,
                squad: None,
            });
        }
        let base = json!({ "namespaceDir": dir, "workspacePath": folder.path, "herdr": true });
        let mut items = base.clone();
        items["prepareWorktree"] = json!(true);
        items["replica"] = self.replica(&dir);
        let started = match self
            .services
            .call("workItems.start", items, START_WAIT)
            .await
        {
            Ok(state) => {
                self.apply_items(&dir, &state);
                let mut squad = base;
                squad["replica"] = self.replica(&dir);
                self.services.call("squad.start", squad, START_WAIT).await
            }
            Err(error) => Err(error),
        };
        match started {
            Ok(state) => {
                self.apply_squad(&dir, &state);
                Ok(())
            }
            Err(error) => {
                self.stop(&dir).await;
                Err(failure_of(error))
            }
        }
    }

    /// `scheduleReconcile` with a fresh replica: Node's host calls it on every
    /// `companyStateChanged` (`workspaceCompanyHost.ts:1102`); the coordinator's start is the first.
    pub fn schedule_reconcile(&self, dir: &str) {
        let params = json!({ "namespaceDir": dir, "replica": self.replica(dir) });
        let services = Arc::clone(&self.services);
        tokio::spawn(async move {
            if let Err(error) = services
                .call(
                    "workItems.scheduleReconcile",
                    params,
                    Duration::from_secs(10),
                )
                .await
            {
                eprintln!("[Pixel Agents] rust workItems.scheduleReconcile failed: {error}");
            }
        });
    }

    /// Closes the folder's squad, then its work items (reverse order), and forgets it.
    pub async fn stop(&self, dir: &str) {
        self.entries().retain(|e| e.dir != dir);
        self.prepare_ids.forget(dir);
        self.turns.forget_folder(dir);
        for method in ["squad.dispose", "workItems.dispose"] {
            let params = json!({ "namespaceDir": dir });
            if let Err(error) = self.services.call(method, params, CLOSE_WAIT).await {
                eprintln!("[Pixel Agents] rust {method} failed: {error}");
            }
        }
    }

    /// The folder's `companyWorkItems` and `companySquad` (the snapshot fan-out).
    #[must_use]
    pub fn views(&self, folder: &Folder) -> Vec<Value> {
        let dir = folder.namespace_dir();
        let entries = self.entries();
        let Some(entry) = entries.iter().find(|e| e.dir == dir) else {
            return Vec::new();
        };
        [&entry.items, &entry.squad]
            .into_iter()
            .flatten()
            .map(|state| state["message"].clone())
            .collect()
    }

    /// Every archived item of the open folders, in open order (`library.workItemArchive`).
    #[must_use]
    pub fn archived(&self) -> Vec<Value> {
        self.entries()
            .iter()
            .filter_map(|e| e.items.as_ref())
            .flat_map(|s| s["archived"].as_array().cloned().unwrap_or_default())
            .collect()
    }

    /// `library.workItemRestore`: restores `id` in the folder that archived it.
    ///
    /// # Errors
    /// The slice's error.
    pub async fn restore(&self, id: &str) -> Result<bool, RpcError> {
        let dir = self.entries().iter().find_map(|e| {
            let archived = e.items.as_ref()?["archived"].as_array()?.clone();
            archived
                .iter()
                .any(|item| item["id"].as_str() == Some(id))
                .then(|| e.dir.clone())
        });
        let Some(dir) = dir else {
            return Ok(false);
        };
        self.member("workItems", &dir, "restore", vec![json!(id)])
            .await?;
        Ok(true)
    }

    /// `<slice>.<member>` with the replica; the answer's state is applied before the result returns.
    async fn member(
        &self,
        slice: &str,
        dir: &str,
        member: &str,
        args: Vec<Value>,
    ) -> Result<Value, RpcError> {
        let params = json!({ "namespaceDir": dir, "args": args, "replica": self.replica(dir) });
        // No deadline in Node (`null`); a day bounds a call the slice never answers.
        let answer = self
            .services
            .call(
                &format!("{slice}.{member}"),
                params,
                Duration::from_hours(24),
            )
            .await?;
        if let Some(state) = answer.get("state").filter(|s| s.is_object()) {
            if slice == "squad" {
                self.apply_squad(dir, state);
            } else {
                self.apply_items(dir, state);
            }
        }
        Ok(answer.get("result").cloned().unwrap_or(Value::Null))
    }

    /// `workItemCommand` (privilege and folder already resolved).
    ///
    /// # Errors
    /// Node's refusals, or the slice's error.
    pub async fn work_item_command(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        rid: Option<&str>,
        folder: &Folder,
    ) -> Result<Value, Failure> {
        let dir = folder.namespace_dir();
        if !self.entries().iter().any(|e| e.dir == dir) {
            return Err(Failure::new(
                "company_unavailable",
                "Thư mục này chưa sẵn sàng để giao việc.",
            ));
        }
        let Some(request_id) = rid else {
            return Err(Failure::new("invalid_request", "Cần có requestId."));
        };
        let (member, command) = work_item_call(kind, msg, request_id)?;
        let args = if member == "checkClaude" {
            vec![]
        } else {
            vec![command]
        };
        let result = self
            .member("workItems", &dir, member, args)
            .await
            .map_err(failure_of)?;
        let mut reply = ok(rid);
        if member == "create" {
            reply["workItemId"] = result;
        }
        Ok(reply)
    }

    /// `squadCommand` (privilege and folder already resolved).
    ///
    /// # Errors
    /// Node's refusals, or the slice's error.
    pub async fn squad_command(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        rid: Option<&str>,
        folder: &Folder,
    ) -> Result<Value, Failure> {
        let dir = folder.namespace_dir();
        if !self.entries().iter().any(|e| e.dir == dir) {
            return Err(Failure::new(
                "company_unavailable",
                "Thư mục này chưa sẵn sàng để giao cho đội.",
            ));
        }
        let Some(request_id) = rid else {
            return Err(Failure::new("invalid_request", "Cần có requestId."));
        };
        let (member, command) = squad_call(kind, msg, request_id);
        let result = self
            .member("squad", &dir, member, vec![command])
            .await
            .map_err(failure_of)?;
        let mut reply = ok(rid);
        if member == "request" {
            reply["squadRunId"] = result;
        }
        Ok(reply)
    }
}

/// The reverse calls the work items and squad slices make (Node's `client.handle` in
/// `rust/workItems.ts` and `rust/squad.ts`).
impl Work {
    /// Answers `<service>.<method>` for the slices.
    pub fn reverse(
        self: &Arc<Self>,
        service: &str,
        method: &str,
        params: Value,
    ) -> pa_rpc::BoxFuture<Result<Value, RpcError>> {
        let work = Arc::clone(self);
        let (service, method) = (service.to_owned(), method.to_owned());
        Box::pin(async move { work.answer(&service, &method, params).await })
    }

    async fn answer(
        self: &Arc<Self>,
        service: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, RpcError> {
        let dir = params["namespaceDir"].as_str().unwrap_or("").to_owned();
        let key = format!("{dir}\u{0}{}", params["id"].as_str().unwrap_or(""));
        match (service, method) {
            ("workItems", "setLiveRunnerLimits") => Ok(Value::Null),
            ("workItems", "prepareWorktree") => {
                let call_id = self
                    .prepare_ids
                    .id_for(&dir, params["key"].as_str().unwrap_or(""))
                    .map_err(|e| RpcError::service("Error", None, e.to_string()))?;
                let call = json!({ "folder": params["folder"], "repo": params["repo"], "worktree": params["worktree"], "callId": call_id });
                self.services
                    .call("projects.prepareWorktree", call, Duration::from_hours(24))
                    .await?;
                Ok(Value::Null)
            }
            ("workItems", "judge") => {
                let text = self.turn(&dir, &key, Who::Judge, &params, None).await?;
                Ok(json!({ "result": text }))
            }
            ("squad", "leader") => {
                let live = LiveTurn {
                    workspace_path: self
                        .folder(&dir)
                        .map_or_else(String::new, |f| f.path.clone()),
                    run_id: params["runId"].as_str().unwrap_or("").to_owned(),
                    started_at: params["startedAt"].clone(),
                };
                let result = match self
                    .turn(&dir, &key, Who::Leader, &params, Some(live))
                    .await
                {
                    Ok(output) => json!({ "output": output }),
                    Err(RpcError::Service { class, message, .. }) => {
                        json!({ "error": { "shown": class == "SquadLeaderError", "message": message } })
                    }
                    Err(other) => {
                        json!({ "error": { "shown": false, "message": other.to_string() } })
                    }
                };
                Ok(json!({ "result": result }))
            }
            ("workItems", "judgeCancel") | ("squad", "leaderCancel") => {
                self.turns.cancel(&self.services, &key);
                Ok(Value::Null)
            }
            ("workItems", "submit" | "openChat" | "wake" | "park") => {
                let folder = self
                    .folder(&dir)
                    .ok_or_else(|| RpcError::Protocol("the folder is closed".to_owned()))?;
                // A call sent again with its key after a pipe drop joins the first (`once`).
                let once_key = params["key"].as_str().map(|k| format!("{dir}\u{0}{k}"));
                let (work, method, keep) = (
                    Arc::clone(self),
                    method.to_owned(),
                    params["keepMs"].clone(),
                );
                let run = async move {
                    let result = crate::company::chat::squad_reverse(
                        &folder,
                        &work.dist_dir,
                        &method,
                        &params,
                    )
                    .await
                    .map_err(|f| (Some(f.code), f.message.unwrap_or_default()))?;
                    Ok(json!({ "result": result, "replica": work.replica(&dir) }))
                };
                self.answers.once(once_key.as_deref(), &keep, run).await
            }
            _ => Err(crate::company::coordinator::reverse_unavailable(
                service, method,
            )),
        }
    }

    /// One judge or leader turn of `dir`'s folder.
    async fn turn(
        self: &Arc<Self>,
        dir: &str,
        key: &str,
        who: Who,
        params: &Value,
        live: Option<LiveTurn>,
    ) -> Result<String, RpcError> {
        let folder = self
            .folder(dir)
            .ok_or_else(|| RpcError::Protocol("the folder is closed".to_owned()))?;
        let models = self
            .models
            .get_or_init(|| crate::company::omp::model_roles(&self.dist_dir, &folder.path))
            .await;
        let command = crate::company::omp::omp_command(&self.dist_dir).map_or_else(
            |_| json!({ "file": "", "args": [] }),
            |c| json!({ "file": c.file, "args": c.args }),
        );
        let settings = self.settings(dir);
        let input = TurnInput {
            cwd: &folder.path,
            prompt: params["prompt"].as_str().unwrap_or(""),
            settings: &settings,
            models,
            command,
            live: live.is_some(),
        };
        let live = Mutex::new(live);
        let seen = Mutex::new(Vec::<String>::new());
        let on_turn = |id: &str| {
            seen.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(id.to_owned());
            let entry = live.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(entry) = entry {
                self.live_turns
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(id.to_owned(), entry);
            }
        };
        let result = self
            .turns
            .run(&self.services, key, who, &input, &on_turn)
            .await;
        let mut turns = self
            .live_turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for id in seen.lock().unwrap_or_else(PoisonError::into_inner).iter() {
            turns.remove(id);
        }
        result
    }

    /// A `runners.turnLive` line of a leader turn, published as `companySquadLive`.
    pub fn turn_live(&self, params: &Value) {
        let Some(id) = params["id"].as_str() else {
            return;
        };
        let message = {
            let turns = self
                .live_turns
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(turn) = turns.get(id) else { return };
            let mut live = params["live"].clone();
            if !live.is_object() {
                return;
            }
            live["startedAt"] = turn.started_at.clone();
            json!({ "type": "companySquadLive", "workspacePath": turn.workspace_path, "runId": turn.run_id, "live": live })
        };
        (self.broadcast)(&message);
    }
}

/// [`Work`] and the project settings as what runs beside each open folder.
pub struct WorkLife {
    /// The work items and squads.
    pub work: Arc<Work>,
    /// The fleet and projects families (`refreshSettings`).
    pub families: Arc<crate::company::family::Families>,
}

impl crate::company::registry::FolderLife for WorkLife {
    fn opened(&self, folder: Arc<Folder>) -> pa_rpc::BoxFuture<Result<(), Failure>> {
        let work = Arc::clone(&self.work);
        Box::pin(async move {
            // The owner's runtime resolves the OMP launch first (`NativeCompanyRuntime`): a
            // machine without one cannot open the folder, as in Node.
            crate::company::omp::omp_command(&work.dist_dir)?;
            work.start(&folder).await
        })
    }

    fn closed(&self, folder: Arc<Folder>) -> pa_rpc::BoxFuture<()> {
        let work = Arc::clone(&self.work);
        Box::pin(async move { work.stop(&folder.namespace_dir()).await })
    }

    fn state_changed(&self, namespace_dir: &str) {
        self.work.schedule_reconcile(namespace_dir);
    }

    fn folders_changed(&self, _open_paths: Vec<String>) {
        // `onFoldersChanged` of cli.ts: herdr, then the ledger, re-tag their items against the
        // folders as they now stand; beside that, a newly opened folder gets its inherited settings.
        let services = Arc::clone(&self.work.services);
        tokio::spawn(async move {
            for method in ["herdr.rescope", "ledger.rescope"] {
                if let Err(error) = services
                    .call(method, json!([]), Duration::from_secs(120))
                    .await
                {
                    eprintln!("[Pixel Agents] rust {method} failed: {error}");
                }
            }
        });
        let families = Arc::clone(&self.families);
        tokio::spawn(async move { families.refresh_settings().await });
    }
}

fn is_string_array(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|list| list.iter().all(Value::is_string))
}

/// `itemFields`: the fields present, or None when one is malformed.
fn item_fields(msg: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for key in ["repo", "agent"] {
        match msg.get(key) {
            None => {}
            Some(Value::String(v)) => {
                out.insert(key.to_owned(), json!(v));
            }
            Some(_) => return None,
        }
    }
    match msg.get("areas") {
        None => {}
        Some(areas) if is_string_array(areas) => {
            out.insert("areas".to_owned(), areas.clone());
        }
        Some(_) => return None,
    }
    match msg.get("role") {
        None => {}
        Some(Value::String(role)) if ITEM_ROLES.contains(&role.as_str()) => {
            out.insert("role".to_owned(), json!(role));
        }
        Some(_) => return None,
    }
    Some(out)
}

/// `createFields`.
fn create_fields(msg: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    if let Some(priority) = msg.get("priority") {
        if !is_work_item_priority(priority) {
            return None;
        }
        out.insert("priority".to_owned(), priority.clone());
    }
    match msg.get("acceptance") {
        None => {}
        Some(v @ Value::String(_)) => {
            out.insert("acceptance".to_owned(), v.clone());
        }
        Some(_) => return None,
    }
    match msg.get("dependsOn") {
        None => {}
        Some(v) if is_string_array(v) => {
            out.insert("dependsOn".to_owned(), v.clone());
        }
        Some(_) => return None,
    }
    out.extend(item_fields(msg)?);
    Some(out)
}

fn invalid(message: &str) -> Failure {
    Failure::new("invalid_request", message)
}

fn assignee_invalid() -> Failure {
    Failure::new("assignee_invalid", "Người nhận việc không hợp lệ.")
}

/// The work items member and its command for one client message, with Node's refusals.
///
/// # Errors
/// Node's validation failures, in Node's order.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per work item command, as workItemCommand of clientCommands.ts"
)]
pub fn work_item_call(
    kind: &str,
    msg: &Map<String, Value>,
    request_id: &str,
) -> Result<(&'static str, Value), Failure> {
    let id = text(msg, "id").unwrap_or("");
    let mut command = json!({ "requestId": request_id });
    let with_id = |mut command: Value| {
        command["id"] = json!(id);
        command
    };
    let call = match kind {
        "companyWorkItemCreate" => {
            let assignee = msg.get("assignee").cloned().unwrap_or(Value::Null);
            if !is_work_item_assignee(&assignee) {
                return Err(assignee_invalid());
            }
            let fields =
                create_fields(msg).ok_or_else(|| invalid("Thông tin việc không hợp lệ."))?;
            command["text"] = json!(text(msg, "text").unwrap_or(""));
            command["assignee"] = assignee;
            for (k, v) in fields {
                command[k] = v;
            }
            ("create", command)
        }
        "companyWorkItemAssign" => {
            let assignee = msg.get("assignee").cloned().unwrap_or(Value::Null);
            if !is_work_item_assignee(&assignee) {
                return Err(assignee_invalid());
            }
            let fields = item_fields(msg).ok_or_else(|| invalid("Thông tin việc không hợp lệ."))?;
            command = with_id(command);
            command["assignee"] = assignee;
            for (k, v) in fields {
                command[k] = v;
            }
            ("assign", command)
        }
        "companyWorkItemFollowUp" => {
            command = with_id(command);
            command["text"] = json!(text(msg, "text").unwrap_or(""));
            ("followUp", command)
        }
        "companyWorkItemMark" => {
            let verdict = text(msg, "verdict");
            if !matches!(verdict, Some("done" | "failed")) {
                return Err(Failure::new(
                    "invalid_work_item_verdict",
                    "Kết quả phải là done hoặc failed.",
                ));
            }
            command = with_id(command);
            command["verdict"] = json!(verdict);
            ("mark", command)
        }
        "companyWorkItemJudge" => ("judgeAgain", with_id(command)),
        "companyWorkItemCleanWorktree" => ("cleanWorktree", with_id(command)),
        "companyWorkItemCloudPush" => ("pushToCloud", with_id(command)),
        "companyWorkItemCloudPull" => ("pullCloud", with_id(command)),
        "companyCloudIssueClose" => {
            let issue = msg.get("issue").and_then(Value::as_f64);
            let valid = issue
                .is_some_and(|n| n.fract() == 0.0 && (1.0..=9_007_199_254_740_991.0).contains(&n));
            if !valid {
                return Err(invalid("Số Issue không hợp lệ."));
            }
            command["issue"] = msg["issue"].clone();
            ("closeCloudIssue", command)
        }
        "companyWorkItemCancel" => {
            command = with_id(command);
            command["keepWorktree"] = json!(msg.get("keepWorktree") == Some(&json!(true)));
            ("cancel", command)
        }
        "companyWorkItemDependencies" => {
            let depends = msg.get("dependsOn").cloned().unwrap_or(Value::Null);
            if !is_string_array(&depends) {
                return Err(invalid("Danh sách việc chờ không hợp lệ."));
            }
            command = with_id(command);
            command["dependsOn"] = depends;
            ("setDependencies", command)
        }
        "companySquadSettingsSet" => {
            let settings = msg.get("settings").cloned().unwrap_or(Value::Null);
            if !is_squad_settings(&settings) {
                return Err(Failure::new(
                    "settings_invalid",
                    "Cài đặt đội không hợp lệ.",
                ));
            }
            command["settings"] = settings;
            ("setSettings", command)
        }
        "companySquadClaudeCheck" => ("checkClaude", command),
        _ => {
            let agent = msg.get("agent").cloned().unwrap_or(Value::Null);
            if !is_work_item_assignee(&agent) {
                return Err(assignee_invalid());
            }
            command["agent"] = agent;
            command["description"] = json!(text(msg, "description").unwrap_or(""));
            ("setRole", command)
        }
    };
    Ok(call)
}

/// The squad member and its command for one client message.
#[must_use]
pub fn squad_call(kind: &str, msg: &Map<String, Value>, request_id: &str) -> (&'static str, Value) {
    let field = |key: &str| json!(text(msg, key).unwrap_or(""));
    if kind == "companySquadRequest" {
        return match text(msg, "fromWorkItemId") {
            Some(from) => (
                "request",
                json!({ "requestId": request_id, "fromWorkItemId": from }),
            ),
            None => (
                "request",
                json!({ "requestId": request_id, "text": field("text") }),
            ),
        };
    }
    let mut command = json!({ "requestId": request_id, "runId": field("runId") });
    let member = match kind {
        "companySquadApprove" => {
            command["proposalId"] = field("proposalId");
            if let Some(rows) = msg.get("rows") {
                command["rows"] = rows.clone();
            }
            "approve"
        }
        "companySquadDismiss" => {
            command["proposalId"] = field("proposalId");
            "dismiss"
        }
        "companySquadCancel" => "cancel",
        "companySquadRemove" => "remove",
        "companySquadReply" => {
            command["text"] = field("text");
            "reply"
        }
        "companySquadClose" => "close",
        _ => "retry",
    };
    (member, command)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-WORK-PREPARE-ID-01: two folders with the same key, and a reopened folder, get
    /// different call ids; the same key sent again in one folder keeps its id.
    #[test]
    fn prepare_call_ids_are_unique_per_folder_and_stable_per_key() {
        let ids = PrepareIds::default();
        let first = ids.id_for("dir-a", "prepareWorktree-0").expect("id");
        assert_eq!(ids.id_for("dir-a", "prepareWorktree-0").expect("id"), first);
        let other = ids.id_for("dir-b", "prepareWorktree-0").expect("id");
        assert_ne!(other, first, "second folder reused the first one's id");
        ids.forget("dir-a");
        let reopened = ids.id_for("dir-a", "prepareWorktree-0").expect("id");
        assert_ne!(reopened, first, "reopened folder reused its old id");
        let fresh = ids.id_for("dir-a", "").expect("id");
        assert_ne!(fresh, ids.id_for("dir-a", "").expect("id"));
    }

    fn msg(value: Value) -> Map<String, Value> {
        let Value::Object(map) = value else {
            panic!("object");
        };
        map
    }

    #[test]
    fn a_create_carries_its_fields_and_refuses_like_node() {
        let herdr = json!({ "kind": "herdr", "paneId": "w1:p1" });
        let (member, command) = work_item_call(
            "companyWorkItemCreate",
            &msg(json!({ "text": "A", "assignee": herdr, "priority": 1, "areas": ["x"] })),
            "r1",
        )
        .expect("valid");
        assert_eq!(member, "create");
        assert_eq!(
            command,
            json!({ "requestId": "r1", "text": "A", "assignee": herdr, "priority": 1, "areas": ["x"] })
        );
        let bogus = work_item_call(
            "companyWorkItemCreate",
            &msg(json!({ "assignee": { "kind": "bogus" } })),
            "r2",
        );
        assert_eq!(bogus.expect_err("bogus").code, "assignee_invalid");
        let role = work_item_call(
            "companyWorkItemCreate",
            &msg(json!({ "assignee": herdr, "role": "director" })),
            "r3",
        );
        assert_eq!(role.expect_err("director").code, "invalid_request");
    }

    #[test]
    fn issue_numbers_and_verdicts_are_checked_first() {
        let zero = work_item_call("companyCloudIssueClose", &msg(json!({ "issue": 0 })), "r");
        assert_eq!(
            zero.expect_err("0").message.as_deref(),
            Some("Số Issue không hợp lệ.")
        );
        let maybe = work_item_call(
            "companyWorkItemMark",
            &msg(json!({ "id": "a", "verdict": "maybe" })),
            "r",
        );
        assert_eq!(maybe.expect_err("maybe").code, "invalid_work_item_verdict");
        let (member, command) =
            work_item_call("companyWorkItemCancel", &msg(json!({ "id": "a" })), "r").expect("ok");
        assert_eq!(
            (member, command["keepWorktree"].clone()),
            ("cancel", json!(false))
        );
    }

    #[test]
    fn squad_requests_name_their_source() {
        let (member, command) = squad_call(
            "companySquadRequest",
            &msg(json!({ "fromWorkItemId": "w" })),
            "r",
        );
        assert_eq!(
            (member, command),
            (
                "request",
                json!({ "requestId": "r", "fromWorkItemId": "w" })
            )
        );
        let (member, command) = squad_call("companySquadRetry", &msg(json!({})), "r");
        assert_eq!(
            (member, command),
            ("retry", json!({ "requestId": "r", "runId": "" }))
        );
    }

    #[test]
    fn compact_proposals_are_the_items_runs_a_compact_squad_proposed() {
        let items = json!({ "message": { "items": [{ "squadRunId": "p2" }, { "squadRunId": "p1" }] }, "archived": [{ "squadRunId": "p3" }] });
        let squad = json!({ "message": { "runs": [
            { "compact": true, "proposalIds": ["p1", "p3"] },
            { "compact": false, "proposalIds": ["p2"] },
        ] } });
        assert_eq!(
            compact_proposals(Some(&items), Some(&squad)),
            vec!["p1", "p3"]
        );
    }

    #[test]
    fn a_service_error_keeps_its_code_and_message() {
        let failure = failure_of(RpcError::service(
            "CompanyError",
            Some("assignee_unknown"),
            "x",
        ));
        assert_eq!(failure, Failure::new("assignee_unknown", "x"));
        let lost = failure_of(RpcError::Disconnected);
        assert_eq!(lost.code, "company_command_failed");
    }
}
