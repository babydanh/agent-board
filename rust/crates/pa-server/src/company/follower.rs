//! The follower half of a company folder (`server/src/company/companyFollowerProxy.ts` and
//! `openFollowerCompanyHost`, `workspaceCompanyHost.ts:1316-1371`): a folder another live
//! board owns is followed, never opened as a second writer.
//!
//! No second executor: a follower opens no store, runs no coordinator, no run, no PTY. Every
//! command is one correlated broker request to the owner, never retried (the owner may already
//! have applied it). Reads come from a bounded poll of the owner's snapshot (1 s); events from a
//! drain poll (250 ms) that hands each frame, tagged with the folder, to the board's sink.
//! A follower that cannot reach its owner reports `company_owner_unavailable`; it never
//! becomes a writer "to make progress".
//!
//! Scope: one [`Follower`] per followed folder, per board process ([`Followers`]); its
//! subscriber lease and terminal leases per follower; nothing per socket or Node generation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::company::broker::{self, BrokerError};
use crate::company::error::{Failure, ok};
use crate::company::fields::{number, object, text};
use crate::company::folder::Store;
use crate::ingress::FALLBACK_REQUEST_ID;

/// `COMPANY_HOST_LOCAL_CLIENT`: the client this board's proxied calls are made for.
pub const CLIENT_ID: &str = "local-surface";
/// `COMPANY_FOLLOWER_POLL_INTERVAL_MS`.
pub const POLL_INTERVAL: Duration = Duration::from_millis(1_000);
/// `COMPANY_FOLLOWER_EVENT_POLL_INTERVAL_MS`.
pub const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// `COMPANY_HOST_DRAIN_LIMIT`.
const DRAIN_LIMIT: u64 = 32;
const OWNER_UNAVAILABLE: &str = "Chủ sở hữu công ty cho workspace này không khả dụng.";
const OWNER_PROTOCOL_ERROR: &str = "Chủ sở hữu công ty trả lời bằng kết quả không dùng được.";
const COMMAND_INVALID: &str = "Lệnh công ty được chuyển tiếp mang nội dung không dùng được.";
/// The only sentence a broker result error carries (`ERROR_TEXT.handler_failed`).
const HANDLER_FAILED: &str = "The company broker handler failed.";
const PENDING: &str = "Thư mục này do một board khác điều khiển; lệnh này chưa chạy được qua board đó dưới engine rust.";
const PROMPT_DELIVERIES: [&str; 3] = ["prompt", "steer", "follow_up"];
const CONTRACT_DECISIONS: [&str; 2] = ["approve", "reject"];
const SESSION_ACTIONS: [&str; 7] = [
    "pause",
    "resume",
    "kill",
    "restart",
    "archive",
    "interrupt",
    "delete",
];
/// `COMPANY_MAX_PROMPT_BYTES`.
const MAX_PROMPT_BYTES: usize = 2 * 1024 * 1024;
/// `COMPANY_TERMINAL_INPUT_MAX_BYTES`.
const TERMINAL_INPUT_MAX_BYTES: usize = 8 * 1024;
const SESSION_NAME_MAX: usize = 60;
const TERMINAL_MAX_COLS: f64 = 1000.0;
const TERMINAL_MAX_ROWS: f64 = 500.0;
const DEFAULT_COLS: f64 = 120.0;
const DEFAULT_ROWS: f64 = 32.0;

/// Where a follower's drained events go (the board's egress-gated broadcast).
pub type Sink = Arc<dyn Fn(&Value) + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn owner_unavailable() -> Failure {
    Failure::new("company_owner_unavailable", OWNER_UNAVAILABLE)
}

fn protocol_error() -> Failure {
    Failure::new("company_owner_protocol_error", OWNER_PROTOCOL_ERROR)
}

fn command_invalid() -> Failure {
    Failure::new("company_command_invalid", COMMAND_INVALID)
}

/// `normalizeFollowerError`: the pipe's own failures mean the owner is unavailable; a code
/// the owner sent about the company crosses untouched.
fn normalize(error: &BrokerError) -> Failure {
    if error.code.starts_with("company_broker_") || !error.code.starts_with("company_") {
        return owner_unavailable();
    }
    Failure::new(&error.code, HANDLER_FAILED)
}

fn rid(request_id: Option<&str>) -> &str {
    request_id.unwrap_or(FALLBACK_REQUEST_ID)
}

fn with_session(mut reply: Value, session_id: &Value) -> Value {
    if session_id.is_string() {
        reply["sessionId"] = session_id.clone();
    }
    reply
}

fn session_key(session_id: &str, run_epoch: f64) -> String {
    format!("{session_id}:{run_epoch}")
}

/// `readCompanyOwnerDescriptor` + `ownerEndpoint`: the owner's endpoint and nonce, read-only.
#[must_use]
pub fn owner_channel(namespace: &Path) -> Option<(String, String)> {
    let bytes = std::fs::read(namespace.join(crate::company::ownership::DESCRIPTOR_FILE)).ok()?;
    let descriptor: Value = serde_json::from_slice(&bytes).ok()?;
    descriptor.get("pid").and_then(Value::as_i64)?;
    let nonce = descriptor["instanceNonce"]
        .as_str()
        .filter(|n| !n.is_empty())?;
    let endpoint = match descriptor["brokerEndpoint"].as_str() {
        Some(endpoint) => endpoint.to_owned(),
        None => broker::endpoint_for(&broker::socket_dir().ok()?, nonce).ok()?,
    };
    Some((endpoint, nonce.to_owned()))
}

/// Whether another live process holds the folder's owner descriptor (a follower's cue).
#[must_use]
pub fn owned_elsewhere(namespace: &Path) -> bool {
    let path = namespace.join(crate::company::ownership::DESCRIPTOR_FILE);
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let pid = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|d| d.get("pid").and_then(Value::as_u64))
        .and_then(|pid| u32::try_from(pid).ok());
    pid.is_some_and(|pid| pid != std::process::id() && crate::engine::pid_alive(pid))
}

/// One followed folder.
pub struct Follower {
    /// The folder's canonical path (the frames are tagged with it).
    pub path: String,
    endpoint: String,
    nonce: String,
    lease: String,
    timeout: Duration,
    snapshot: Mutex<Option<Value>>,
    /// The folder's store, never loaded: artifacts and logs only (opened on first use).
    store: Mutex<Option<Arc<Mutex<Store>>>>,
    /// The home of the Claude transcripts a session log falls back to.
    home: Option<PathBuf>,
    namespace: PathBuf,
    /// Session key to the control lease the owner granted this board.
    terminals: Mutex<HashMap<String, String>>,
    /// A drain sinks its frames under the read half; an attach holds the write half until its
    /// replies are delivered, so no live frame of the session overtakes the lease grant.
    sinking: tokio::sync::RwLock<()>,
    stop: watch::Sender<bool>,
}

impl std::fmt::Debug for Follower {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Follower")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl Follower {
    /// `start`: subscribes, reads one snapshot to prove the owner answers, then polls.
    ///
    /// # Errors
    /// `company_owner_unavailable` without a descriptor or an answering owner.
    pub async fn start(path: &str, namespace: &Path, sink: Sink) -> Result<Arc<Self>, Failure> {
        Self::start_with(path, namespace, sink, broker::REQUEST_TIMEOUT, None).await
    }

    async fn start_with(
        path: &str,
        namespace: &Path,
        sink: Sink,
        timeout: Duration,
        home: Option<PathBuf>,
    ) -> Result<Arc<Self>, Failure> {
        let (endpoint, nonce) = owner_channel(namespace).ok_or_else(owner_unavailable)?;
        let lease = crate::discovery::random_uuid().map_err(|_| owner_unavailable())?;
        let follower = Arc::new(Self {
            path: path.to_owned(),
            endpoint,
            nonce,
            lease,
            timeout,
            snapshot: Mutex::default(),
            store: Mutex::default(),
            home,
            namespace: namespace.to_path_buf(),
            terminals: Mutex::default(),
            sinking: tokio::sync::RwLock::new(()),
            stop: watch::channel(false).0,
        });
        let started = async {
            follower
                .send(
                    "company.events.subscribe",
                    json!({ "leaseId": follower.lease }),
                )
                .await?;
            follower.refresh().await
        };
        if let Err(failure) = started.await {
            // Node's failed start sends nothing more: a hung owner must not hold `follow` again.
            follower.stop.send_replace(true);
            return Err(failure);
        }
        follower.spawn_polls(sink);
        Ok(follower)
    }

    /// One correlated request with the privilege proof; never retried.
    async fn send(&self, command: &str, body: Value) -> Result<Value, Failure> {
        if *self.stop.borrow()
            && command != "company.events.unsubscribe"
            && command != "terminal.detach"
        {
            return Err(owner_unavailable());
        }
        let mut params =
            json!({ "privileged": true, "executionAllowed": true, "clientId": CLIENT_ID });
        if let Value::Object(body) = body {
            for (key, value) in body {
                params[key] = value;
            }
        }
        broker::request(
            &self.endpoint,
            &self.nonce,
            command,
            Some(params),
            self.timeout,
        )
        .await
        .map_err(|e| normalize(&e))
    }

    async fn refresh(&self) -> Result<(), Failure> {
        let value = self.send("company.snapshot", json!({})).await?;
        let snapshot = value.get("snapshot").filter(|s| s["revision"].is_number());
        let snapshot = snapshot.ok_or_else(protocol_error)?;
        *lock(&self.snapshot) = Some(snapshot.clone());
        Ok(())
    }

    async fn drain(&self, sink: &Sink) -> Result<(), Failure> {
        let _sinking = self.sinking.read().await;
        let body = json!({ "leaseId": self.lease, "limit": DRAIN_LIMIT });
        let value = self.send("company.events.drain", body).await?;
        let messages = value["messages"].as_array().cloned().unwrap_or_default();
        for message in messages.into_iter().filter(Value::is_object) {
            sink(&tagged(message, &self.path));
        }
        Ok(())
    }

    /// The two bounded polls; a failed read keeps the last projection and tries again.
    fn spawn_polls(self: &Arc<Self>, sink: Sink) {
        let poll = |weak: Weak<Self>, interval: Duration, sink: Option<Sink>| {
            let mut stop = self.stop.subscribe();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        () = tokio::time::sleep(interval) => {}
                        _ = stop.changed() => return,
                    }
                    let Some(follower) = weak.upgrade() else {
                        return;
                    };
                    let _ = match &sink {
                        Some(sink) => follower.drain(sink).await,
                        None => follower.refresh().await,
                    };
                }
            });
        };
        poll(Arc::downgrade(self), POLL_INTERVAL, None);
        poll(Arc::downgrade(self), EVENT_POLL_INTERVAL, Some(sink));
    }

    /// The folder's store at its namespace (Node's follower `services.store`), opened once.
    fn store(&self) -> Result<Arc<Mutex<Store>>, Failure> {
        let mut slot = lock(&self.store);
        if let Some(store) = slot.as_ref() {
            return Ok(Arc::clone(store));
        }
        let fs = crate::company::os_fs::OsFs;
        let workspace = pa_domain::company::store::canonicalize_workspace(&fs, &self.path)?;
        let ids = crate::company::folder::CsprngIds;
        let store = Store::open_dir(fs, ids, self.namespace.clone(), workspace, None)?;
        let store = Arc::new(Mutex::new(store));
        *slot = Some(Arc::clone(&store));
        Ok(store)
    }

    /// The owner's last polled projection.
    #[must_use]
    pub fn snapshot(&self) -> Option<Value> {
        lock(&self.snapshot).clone()
    }

    /// `holdsId`: from the owner's last polled projection.
    #[must_use]
    pub fn holds_id(&self, id: &str) -> bool {
        let snapshot = lock(&self.snapshot);
        let Some(snapshot) = snapshot.as_ref() else {
            return false;
        };
        ["sessions", "tasks", "contracts", "questions", "prompts"]
            .iter()
            .any(|key| {
                snapshot[*key]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["id"] == id))
            })
    }

    /// `dispose`: stops polling, gives back this board's terminal leases and its
    /// subscription (best effort, never re-sent), and leaves the owner's work running.
    pub async fn dispose(&self) {
        if self.stop.send_replace(true) {
            return;
        }
        let held: Vec<(String, String)> = lock(&self.terminals).drain().collect();
        for (key, lease) in held {
            let Some((session, epoch)) = key.rsplit_once(':') else {
                continue;
            };
            let epoch: f64 = epoch.parse().unwrap_or(0.0);
            let body = json!({ "sessionId": session, "runEpoch": epoch, "leaseId": lease, "releasing": true });
            let _ = self.send("terminal.detach", body).await;
        }
        let _ = self
            .send(
                "company.events.unsubscribe",
                json!({ "leaseId": self.lease }),
            )
            .await;
    }
}

/// The owner's frames are untagged on the channel; this board tags its folder frames with the
/// folder. Terminal frames stay untagged, as `workspaceRegistry.ts` sends them.
pub(crate) fn tagged(mut message: Value, path: &str) -> Value {
    let kind = message["type"].as_str().unwrap_or_default();
    if !matches!(kind, "terminalSnapshot" | "terminalData" | "terminalClosed") {
        message["workspacePath"] = json!(path);
    }
    message
}

fn invalid(code: &str, message: impl Into<String>) -> Failure {
    Failure::new(code, message)
}

/// `terminalSizeField`: absent or null takes `default`; else an integer from 1 to `max`.
fn size(msg: &Map<String, Value>, key: &str, max: f64, default: Option<f64>) -> Option<f64> {
    match msg.get(key) {
        None | Some(Value::Null) => default,
        Some(value) => value
            .as_f64()
            .filter(|n| n.fract() == 0.0 && (1.0..=max).contains(n)),
    }
}

/// A run epoch the proxy may send: a non-negative integer (`companyFollowerProxy.ts`).
fn epoch_ok(epoch: f64) -> bool {
    epoch.fract() == 0.0 && epoch >= 0.0
}

impl Follower {
    /// [`Self::run`], its result handed to `deliver`. A `terminalAttach` keeps the drain poll
    /// quiet until `deliver` returns: the reply grants the socket's egress lease and must reach
    /// the socket before the session's live frames (`clientCommands.ts` 1735-1747 sends the reply
    /// and the replay in one turn); a frame drained first would be dropped by the gate.
    pub async fn run_and_deliver(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
        deliver: impl FnOnce(Result<Vec<Value>, Failure>),
    ) {
        let _quiet = if kind == "terminalAttach" {
            Some(self.sinking.write().await)
        } else {
            None
        };
        deliver(self.run(kind, msg, request_id).await);
    }

    /// One `/ws` company command over the owner (`clientCommands.ts` on the proxied
    /// coordinator and terminal); the replies to send, in order.
    ///
    /// # Errors
    /// Node's validation refusals; the owner's `company_*` code; `company_owner_unavailable`.
    pub async fn run(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<Vec<Value>, Failure> {
        match kind {
            "companySnapshotRequest" => {
                let snapshot = self.snapshot().ok_or_else(owner_unavailable)?;
                Ok(vec![
                    json!({ "type": "companySnapshot", "requestId": rid(request_id), "snapshot": snapshot, "workspacePath": self.path }),
                ])
            }
            "companyModelCatalogRequest" => {
                let entries = self.send("company.modelCatalog", json!({})).await?;
                if !entries.is_array() {
                    return Err(protocol_error());
                }
                Ok(vec![
                    json!({ "type": "companyModelCatalog", "requestId": rid(request_id), "entries": entries }),
                ])
            }
            "companyOmpSessionsRequest" => {
                let value = self.send("company.omp.sessions", json!({})).await?;
                if !value["folder"].is_string() || !value["sessions"].is_array() {
                    return Err(protocol_error());
                }
                Ok(vec![
                    json!({ "type": "companyOmpSessions", "requestId": rid(request_id), "folder": value["folder"], "sessions": value["sessions"] }),
                ])
            }
            "companySessionInfoRequest" => self.session_info(msg, request_id).await,
            // Node's follower serves these from the folder's own disk (its store and root).
            "companyFileListRequest"
            | "companyFileReadRequest"
            | "companyArtifactRequest"
            | "companyAttachmentUpload"
            | "companySessionLogRequest" => {
                let store = self.store()?;
                let disk = crate::company::local::Disk {
                    root: &self.path,
                    store: &store,
                    home: self.home.as_deref(),
                };
                crate::company::local::run(kind, msg, request_id, &disk)
            }
            "terminalAttach" => self.attach(msg, request_id).await,
            "terminalInput" | "terminalResize" | "terminalDetach" => {
                self.terminal(kind, msg, request_id).await
            }
            _ => self
                .coordinate(kind, msg, request_id)
                .await
                .map(|r| vec![r]),
        }
    }

    async fn session_info(
        &self,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<Vec<Value>, Failure> {
        let id = text(msg, "sessionId")
            .filter(|id| pa_domain::company::session_log::is_session_log_id(id))
            .ok_or_else(|| invalid("invalid_session_info_request", "Cần có sessionId hợp lệ."))?;
        let info = self
            .send("company.session.info", json!({ "id": id }))
            .await?;
        if !info["collectedAt"].is_string() {
            return Err(protocol_error());
        }
        Ok(vec![
            json!({ "type": "companySessionInfo", "requestId": rid(request_id), "sessionId": id, "info": info }),
        ])
    }

    /// The coordinator commands: Node's `/ws` checks, the proxy's checks, one request.
    async fn coordinate(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<Value, Failure> {
        match kind {
            "companyPromptSubmit" => self.submit(msg, request_id).await,
            "companyContractDecision" => {
                let id = text(msg, "contractId").filter(|id| !id.is_empty());
                let decision = text(msg, "decision").filter(|d| CONTRACT_DECISIONS.contains(d));
                let (Some(id), Some(revision), Some(decision)) =
                    (id, number(msg, "revision"), decision)
                else {
                    return Err(invalid(
                        "invalid_contract_decision",
                        "Cần có id hợp đồng, revision và quyết định.",
                    ));
                };
                if !epoch_ok(revision) {
                    return Err(command_invalid());
                }
                let mut body = json!({ "id": id, "revision": revision, "decision": decision });
                if let Some(note) = text(msg, "note") {
                    body["note"] = json!(note);
                }
                self.send("company.contract.decide", body).await?;
                Ok(ok(request_id))
            }
            "companyQuestionAnswer" => {
                let answer = object(msg, "answer")
                    .ok_or_else(|| invalid("invalid_answer", "Cần có payload trả lời."))?;
                if !answer.get("requestId").is_some_and(Value::is_string) {
                    return Err(command_invalid());
                }
                self.send("company.question.answer", json!({ "input": answer }))
                    .await?;
                Ok(ok(text(answer, "requestId").or(request_id)))
            }
            "companySessionControl" => {
                let id = text(msg, "sessionId").filter(|id| !id.is_empty());
                let action = text(msg, "action").filter(|a| SESSION_ACTIONS.contains(a));
                let (Some(id), Some(epoch), Some(action)) = (id, number(msg, "runEpoch"), action)
                else {
                    return Err(invalid(
                        "invalid_session_control",
                        "Cần có id phiên, run epoch và hành động.",
                    ));
                };
                if !epoch_ok(epoch) {
                    return Err(command_invalid());
                }
                let body = json!({ "id": id, "action": action, "runEpoch": epoch });
                self.send("company.session.control", body).await?;
                Ok(ok(request_id))
            }
            _ => self.coordinate_more(kind, msg, request_id).await,
        }
    }

    async fn coordinate_more(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<Value, Failure> {
        match kind {
            "companySessionRename" => {
                let id = text(msg, "sessionId")
                    .filter(|id| pa_domain::company::session_log::is_session_log_id(id));
                let name = text(msg, "name").unwrap_or("").trim();
                let length = name.encode_utf16().count();
                let (Some(id), true) = (id, (1..=SESSION_NAME_MAX).contains(&length)) else {
                    return Err(invalid(
                        "invalid_session_rename",
                        format!(
                            "Cần có sessionId hợp lệ và tên từ 1 đến {SESSION_NAME_MAX} ký tự."
                        ),
                    ));
                };
                self.send("company.session.rename", json!({ "id": id, "name": name }))
                    .await?;
                Ok(ok(request_id))
            }
            "companyPromptCancel" => {
                let id = text(msg, "promptId").filter(|id| !id.is_empty());
                let id = id.ok_or_else(|| invalid("invalid_prompt_cancel", "Cần có id prompt."))?;
                self.send("company.prompt.cancel", json!({ "promptId": id }))
                    .await?;
                Ok(ok(request_id))
            }
            "companySessionResume" => {
                let file = text(msg, "file").filter(|f| !f.is_empty());
                let file = file.ok_or_else(|| {
                    invalid("invalid_session_resume", "Cần có đường dẫn file phiên OMP.")
                })?;
                let value = self
                    .send("company.session.resume", json!({ "file": file }))
                    .await?;
                let id = value
                    .get("sessionId")
                    .filter(|id| id.is_string())
                    .ok_or_else(protocol_error)?;
                Ok(with_session(ok(request_id), id))
            }
            "companyChatNew" => {
                let value = self.send("company.chat.new", json!({})).await?;
                let id = value
                    .get("sessionId")
                    .filter(|id| id.is_string())
                    .ok_or_else(protocol_error)?;
                Ok(with_session(ok(request_id), id))
            }
            "companySettingsUpdate" => {
                let profiles = object(msg, "roleProfiles")
                    .ok_or_else(|| invalid("invalid_settings", "Cần có roleProfiles."))?;
                self.send(
                    "company.settings.update",
                    json!({ "roleProfiles": profiles }),
                )
                .await?;
                Ok(ok(request_id))
            }
            // Work items and squads have no follower half (`clientCommands.ts` 1283-1287, 1421-1425).
            _ if kind.starts_with("companyWorkItem") || kind.starts_with("companyCloud") => {
                Err(Failure::new(
                    "company_unavailable",
                    "Thư mục này chưa sẵn sàng để giao việc.",
                ))
            }
            _ if kind.starts_with("companySquad") || kind == "companyAgentRoleSet" => {
                Err(Failure::new(
                    "company_unavailable",
                    "Thư mục này chưa sẵn sàng để giao cho đội.",
                ))
            }
            _ => Err(Failure::new(crate::ingress::PENDING_CODE, PENDING)),
        }
    }

    async fn submit(
        &self,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<Value, Failure> {
        let prompt = object(msg, "prompt");
        let body = prompt.and_then(|p| text(p, "text"));
        let delivery = prompt
            .and_then(|p| text(p, "delivery"))
            .filter(|d| PROMPT_DELIVERIES.contains(d));
        let (Some(prompt), Some(body), Some(_)) = (prompt, body, delivery) else {
            return Err(invalid(
                "invalid_prompt",
                "Cần có nội dung prompt và cách gửi.",
            ));
        };
        if text(prompt, "mode").is_some_and(|mode| mode != "chat" && mode != "company") {
            return Err(invalid(
                "invalid_prompt",
                "Chế độ prompt phải là chat hoặc company.",
            ));
        }
        let answer_id = text(prompt, "requestId").or(request_id);
        if body.len() > MAX_PROMPT_BYTES {
            return Err(invalid(
                "prompt_too_large",
                format!("Prompt vượt quá {MAX_PROMPT_BYTES} byte."),
            ));
        }
        if !prompt.get("requestId").is_some_and(Value::is_string) {
            return Err(command_invalid());
        }
        let value = self
            .send("company.prompt.submit", json!({ "input": prompt }))
            .await?;
        let stored = value
            .get("prompt")
            .filter(|p| p.is_object())
            .ok_or_else(protocol_error)?;
        Ok(with_session(ok(answer_id), &stored["targetSessionId"]))
    }

    async fn attach(
        &self,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<Vec<Value>, Failure> {
        let (session, epoch) = (
            text(msg, "sessionId").filter(|s| !s.is_empty()),
            number(msg, "runEpoch"),
        );
        let (Some(session), Some(epoch)) = (session, epoch) else {
            return Err(invalid(
                "invalid_terminal_attach",
                "Cần có sessionId và runEpoch.",
            ));
        };
        let cols = size(msg, "cols", TERMINAL_MAX_COLS, Some(DEFAULT_COLS));
        let rows = size(msg, "rows", TERMINAL_MAX_ROWS, Some(DEFAULT_ROWS));
        let (Some(cols), Some(rows)) = (cols, rows) else {
            return Err(invalid(
                "invalid_terminal_attach",
                "cols và rows phải là số nguyên từ 1 đến 1000 và 500.",
            ));
        };
        let body = json!({ "sessionId": session, "runEpoch": epoch, "cols": cols, "rows": rows, "leaseId": self.lease });
        let value = self.send("terminal.attach", body).await?;
        let lease = value["leaseId"].as_str().filter(|l| !l.is_empty());
        let (Some(lease), true, true) =
            (lease, value["cols"].is_number(), value["rows"].is_number())
        else {
            return Err(protocol_error());
        };
        lock(&self.terminals).insert(session_key(session, epoch), lease.to_owned());
        let mut replies = vec![json!({
            "type": "terminalAttached", "requestId": rid(request_id), "sessionId": session,
            "runEpoch": epoch, "leaseId": lease, "cols": value["cols"], "rows": value["rows"],
        })];
        let replay = &value["replay"];
        if replay["seq"].is_number() && replay["data"].is_string() {
            replies.push(json!({ "type": "terminalSnapshot", "sessionId": session, "runEpoch": epoch, "seq": replay["seq"], "data": replay["data"] }));
        }
        Ok(replies)
    }

    async fn terminal(
        &self,
        kind: &str,
        msg: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<Vec<Value>, Failure> {
        let session = text(msg, "sessionId").filter(|s| !s.is_empty());
        let lease = text(msg, "leaseId").filter(|l| !l.is_empty());
        let epoch = number(msg, "runEpoch");
        let (command, body) = match kind {
            "terminalInput" => {
                let (Some(session), Some(epoch), Some(data), Some(lease)) =
                    (session, epoch, text(msg, "data"), lease)
                else {
                    return Err(invalid(
                        "invalid_terminal_input",
                        "Cần có sessionId, runEpoch, data và leaseId.",
                    ));
                };
                if data.len() > TERMINAL_INPUT_MAX_BYTES {
                    return Err(invalid(
                        "terminal_input_too_large",
                        format!("Chunk input vượt quá {TERMINAL_INPUT_MAX_BYTES} byte."),
                    ));
                }
                (
                    "terminal.write",
                    json!({ "sessionId": session, "runEpoch": epoch, "data": data, "leaseId": lease }),
                )
            }
            "terminalResize" => {
                let cols = size(msg, "cols", TERMINAL_MAX_COLS, None);
                let rows = size(msg, "rows", TERMINAL_MAX_ROWS, None);
                let (Some(session), Some(epoch), Some(cols), Some(rows), Some(lease)) =
                    (session, epoch, cols, rows, lease)
                else {
                    return Err(invalid(
                        "invalid_terminal_resize",
                        "Cần có sessionId, runEpoch, leaseId và cols, rows là số nguyên từ 1 đến 1000 và 500.",
                    ));
                };
                (
                    "terminal.resize",
                    json!({ "sessionId": session, "runEpoch": epoch, "cols": cols, "rows": rows, "leaseId": lease }),
                )
            }
            _ => {
                let (Some(session), Some(epoch), Some(lease)) = (session, epoch, lease) else {
                    return Err(invalid(
                        "invalid_terminal_detach",
                        "Cần có sessionId, runEpoch và leaseId.",
                    ));
                };
                (
                    "terminal.detach",
                    json!({ "sessionId": session, "runEpoch": epoch, "leaseId": lease }),
                )
            }
        };
        self.send(command, body.clone()).await?;
        if command == "terminal.detach" {
            let key = session_key(
                body["sessionId"].as_str().unwrap_or(""),
                body["runEpoch"].as_f64().unwrap_or(0.0),
            );
            let mut held = lock(&self.terminals);
            if held.get(&key).map(String::as_str) == body["leaseId"].as_str() {
                held.remove(&key);
            }
        }
        Ok(vec![ok(request_id)])
    }
}

/// The followed folders of one board.
#[derive(Default)]
pub struct Followers {
    open: Mutex<HashMap<String, Arc<Follower>>>,
    starting: tokio::sync::Mutex<()>,
    home: Option<PathBuf>,
}

impl std::fmt::Debug for Followers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Followers").finish_non_exhaustive()
    }
}

impl Followers {
    /// The followers of a board whose home is `home` (the Claude transcripts' home).
    #[must_use]
    pub fn with_home(home: PathBuf) -> Self {
        Self {
            home: Some(home),
            ..Self::default()
        }
    }

    /// The follower of the folder at canonical `path`.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<Arc<Follower>> {
        lock(&self.open)
            .get(&crate::egress::path_key(path))
            .cloned()
    }

    /// Every followed folder.
    #[must_use]
    pub fn all(&self) -> Vec<Arc<Follower>> {
        lock(&self.open).values().cloned().collect()
    }

    /// The follower whose owner's projection holds `id`.
    #[must_use]
    pub fn holding(&self, id: &str) -> Option<Arc<Follower>> {
        lock(&self.open).values().find(|f| f.holds_id(id)).cloned()
    }

    /// Follows the folder at canonical `path` (once; a second call gets the same follower).
    ///
    /// # Errors
    /// As [`Follower::start`].
    pub async fn follow(
        &self,
        path: &str,
        namespace: &Path,
        sink: Sink,
    ) -> Result<Arc<Follower>, Failure> {
        let _starting = self.starting.lock().await;
        if let Some(follower) = self.get(path) {
            return Ok(follower);
        }
        let home = self.home.clone();
        let follower =
            Follower::start_with(path, namespace, sink, broker::REQUEST_TIMEOUT, home).await?;
        lock(&self.open).insert(crate::egress::path_key(path), Arc::clone(&follower));
        Ok(follower)
    }

    /// Stops following `path`; whether it was followed.
    pub async fn forget(&self, path: &str) -> bool {
        let removed = lock(&self.open).remove(&crate::egress::path_key(path));
        let Some(follower) = removed else {
            return false;
        };
        follower.dispose().await;
        true
    }
}

#[cfg(test)]
#[path = "follower_tests.rs"]
mod tests;
