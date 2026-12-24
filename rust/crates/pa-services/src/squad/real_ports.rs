//! The squad ports a folder's instance serves (Node's `startSquad` wiring, `squadWiring.ts`): the
//! work items in process, herdr from the required slice, the squad file from the host, and the
//! leader turn from Node by a reverse call (B) that a dropped pipe sends again with the same key.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use pa_domain::company::squad::members::{
    AgentView, HerdrView, MemberItem, MemberSources, RoleView, SessionView, squad_members,
};
use pa_domain::company::squad::model::{
    ParsedSquadFile, SquadFile, SquadMember, parse_squad_text, squad_file_text,
};
use pa_domain::company::work_items::store::corrupt_file_name;
use pa_rpc::{BoxFuture, Hub, RpcError};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::ports::{Abort, LeaderFailure, LeaderTurn, PortError, SquadPorts};
use super::{NAME, lock};
use crate::herdr::Herdr;
use crate::work_items::{SquadLink, WorkItemsView, random_uuid};

/// File name inside the folder's company namespace directory (`SQUAD_FILE_NAME`).
const SQUAD_FILE_NAME: &str = "squad-runs.json";
/// A leader turn has its own deadline in Node (`SQUAD_TURN_TIMEOUT_MS`); this is only the backstop
/// for a turn Node never answers.
const LEADER_CALL: Duration = Duration::from_mins(30);
/// `leaderCancel` is answered at once.
const CANCEL_CALL: Duration = Duration::from_secs(60);

/// The ports of one folder's squad.
pub(super) struct RealPorts {
    this: Weak<Self>,
    hub: Hub,
    generation: u64,
    dir: PathBuf,
    workspace: String,
    herdr: Option<Arc<Herdr>>,
    link: SquadLink,
    /// The last view the work items gave, should one ever fail to read back.
    last_view: Mutex<Option<WorkItemsView>>,
    disposed: AtomicBool,
    /// Bumped at each resync of this folder and at dispose: leader calls whose outcome a dropped
    /// pipe left unknown wait on it to be sent again.
    resumed: watch::Sender<u64>,
}

impl RealPorts {
    pub(super) fn new(
        hub: Hub,
        generation: u64,
        dir: &str,
        workspace: &str,
        herdr: Option<Arc<Herdr>>,
        link: SquadLink,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            hub,
            generation,
            dir: PathBuf::from(dir),
            workspace: workspace.to_owned(),
            herdr,
            link,
            last_view: Mutex::new(None),
            disposed: AtomicBool::new(false),
            resumed: watch::Sender::new(0),
        })
    }

    pub(super) fn apply_replica(&self, replica: &Value) {
        self.link.apply_replica(replica);
    }

    /// The resync: leader calls the pipe dropped go again.
    pub(super) fn resume(&self) {
        self.resumed.send_modify(|n| *n += 1);
    }

    /// The close began: no leader call is sent again from now on.
    pub(super) fn dispose(&self) {
        self.disposed.store(true, Ordering::SeqCst);
        self.resumed.send_modify(|n| *n += 1);
    }

    fn connected(&self) -> bool {
        self.hub.generation() == Some(self.generation)
    }

    fn namespace_dir(&self) -> String {
        self.dir.to_string_lossy().into_owned()
    }

    fn self_arc(&self) -> Arc<Self> {
        self.this
            .upgrade()
            .unwrap_or_else(|| unreachable!("RealPorts outlived its Arc"))
    }

    /// A reverse call sent again after a pipe drop, with the same params (its key) and `keepMs`,
    /// how long Node keeps its answer: `Disconnected`/`NotConnected` leave its outcome unknown, so
    /// it waits for the resync instead of failing. Once the folder closed, a call already sent
    /// answers `outcome_unknown` (nothing is done with it).
    fn call_again(
        self: Arc<Self>,
        method: &str,
        mut params: Value,
        timeout: Duration,
    ) -> BoxFuture<Result<Value, CallError>> {
        params["namespaceDir"] = json!(self.namespace_dir());
        let method = format!("{NAME}.{method}");
        let deadline = tokio::time::Instant::now() + timeout;
        Box::pin(async move {
            let mut sent = false;
            loop {
                let mut resumed = self.resumed.subscribe();
                if self.disposed.load(Ordering::SeqCst) {
                    return Err(if sent {
                        CallError::OutcomeUnknown
                    } else {
                        CallError::Failed(RpcError::Disconnected.to_string())
                    });
                }
                if self.connected() {
                    // Never more than the whole wait: clocks of two cores may disagree.
                    let left = deadline
                        .saturating_duration_since(tokio::time::Instant::now())
                        .min(timeout);
                    if left.is_zero() {
                        return Err(CallError::Failed(RpcError::Timeout(timeout).to_string()));
                    }
                    let mut params = params.clone();
                    params["keepMs"] = json!(u64::try_from(left.as_millis()).unwrap_or(u64::MAX));
                    sent = true;
                    match self.hub.call(&method, params, left).await {
                        Err(RpcError::Disconnected | RpcError::NotConnected) => {}
                        Err(RpcError::Service { message, .. }) => {
                            return Err(CallError::Failed(message));
                        }
                        Err(other) => return Err(CallError::Failed(other.to_string())),
                        Ok(answer) => return Ok(answer),
                    }
                }
                tokio::select! {
                    _ = resumed.changed() => {}
                    () = tokio::time::sleep_until(deadline) => {
                        return Err(CallError::Failed(RpcError::Timeout(timeout).to_string()));
                    }
                }
            }
        })
    }

    fn roster(&self) -> Option<HerdrView> {
        let roster = self.herdr.as_ref()?.link().roster();
        Some(HerdrView {
            available: roster.available,
            agents: roster
                .agents
                .into_iter()
                .map(|agent| AgentView {
                    pane_id: agent.pane_id,
                    name: agent.name,
                    status: serde_json::to_value(agent.status)
                        .ok()
                        .and_then(|status| status.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                    cwd: agent.cwd,
                    title: agent.title,
                    repo: agent.repo,
                    branch: agent.branch,
                    workspace_path: agent.workspace_path,
                })
                .collect(),
        })
    }
}

/// How a reverse call ended without an answer.
enum CallError {
    /// Sent, then the pipe dropped and the folder closed: Node may have run it.
    OutcomeUnknown,
    Failed(String),
}

impl SquadPorts for RealPorts {
    fn work_items(&self) -> WorkItemsView {
        let mut last = lock(&self.last_view);
        if let Some(view) = self.link.view() {
            *last = Some(view.clone());
            return view;
        }
        last.clone()
            .unwrap_or_else(|| unreachable!("the work items' state reads back"))
    }

    fn create_work_items(
        &self,
        drafts: Value,
        squad_run_id: &str,
    ) -> BoxFuture<Result<Vec<String>, PortError>> {
        let call = self.link.create_work_items(drafts, squad_run_id);
        Box::pin(async move {
            match call.await {
                Ok(ids) => Ok(serde_json::from_value(ids).unwrap_or_default()),
                Err(RpcError::Service { code, message, .. }) => Err(PortError { code, message }),
                Err(other) => Err(PortError {
                    code: None,
                    message: other.to_string(),
                }),
            }
        })
    }

    fn members(&self, view: &WorkItemsView) -> Vec<SquadMember> {
        let sources = MemberSources {
            workspace_path: self.workspace.clone(),
            herdr: self.roster(),
            sessions: self
                .link
                .sessions()
                .into_iter()
                .map(|session| SessionView {
                    id: session.id,
                    code: session.code,
                    name: session.name,
                    status: session.status,
                })
                .collect(),
            roles: view
                .message
                .roles
                .iter()
                .map(|role| RoleView {
                    agent: role.agent.clone(),
                    description: role.description.clone(),
                })
                .collect(),
            items: view
                .message
                .items
                .iter()
                .map(|item| MemberItem {
                    sequence: item.sequence,
                    assignee: item.assignee.clone(),
                    status: item.status,
                })
                .collect(),
        };
        squad_members(&sources)
    }

    fn leader(&self, turn: LeaderTurn, abort: Abort) -> BoxFuture<Result<String, LeaderFailure>> {
        let ports = self.self_arc();
        let params = json!({
            "id": turn.key,
            "runId": turn.run_id,
            "startedAt": turn.started_at,
            "prompt": turn.prompt,
        });
        let call = Arc::clone(&ports).call_again("leader", params, LEADER_CALL);
        Box::pin(async move {
            tokio::select! {
                answer = call => leader_answer(answer),
                () = abort.aborted() => {
                    // Node's runner stops on the signal; the answer is not waited for.
                    let cancel = json!({ "id": turn.key, "namespaceDir": ports.namespace_dir() });
                    if ports.connected() {
                        let hub = ports.hub.clone();
                        tokio::spawn(async move {
                            let _ = hub.call(&format!("{NAME}.leaderCancel"), cancel, CANCEL_CALL).await;
                        });
                    }
                    Err(LeaderFailure::Other("Đã huỷ.".to_owned()))
                }
            }
        })
    }

    fn load(&self) -> BoxFuture<Result<ParsedSquadFile, String>> {
        let dir = self.dir.clone();
        Box::pin(async move {
            let path = dir.join(SQUAD_FILE_NAME);
            // Read as Node's utf-8 read does: bytes that are not UTF-8 make the file corrupt (moved
            // aside below), never a folder that cannot open.
            let text = match tokio::fs::read(&path).await {
                Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.to_string()),
            };
            let parsed = parse_squad_text(text.as_deref());
            if parsed.corrupt {
                // Moved aside first, so the next save cannot overwrite what the user may inspect.
                let aside = dir.join(corrupt_file_name(
                    SQUAD_FILE_NAME,
                    chrono::Utc::now().timestamp_millis(),
                ));
                tokio::fs::rename(&path, aside)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            Ok(parsed)
        })
    }

    fn save(&self, file: SquadFile) -> BoxFuture<Result<(), String>> {
        let dir = self.dir.clone();
        Box::pin(async move {
            let path = dir.join(SQUAD_FILE_NAME);
            let text = squad_file_text(&file);
            // A temp name only Rust writes, so it never meets Node's `squad-runs.json.tmp`.
            let tmp = dir.join(format!("{SQUAD_FILE_NAME}.rust.tmp"));
            let write = async {
                tokio::fs::create_dir_all(&dir).await?;
                let mut handle = tokio::fs::File::create(&tmp).await?;
                tokio::io::AsyncWriteExt::write_all(&mut handle, text.as_bytes()).await?;
                handle.sync_all().await?;
                drop(handle);
                tokio::fs::rename(&tmp, &path).await
            };
            write.await.map_err(|error| error.to_string())
        })
    }

    fn publish_state(&self, version: u64, message: Value) {
        if self.connected() {
            // Past the frame bound the state goes out shortened (`wire.rs`), never skipped.
            let mut frame =
                super::wire::wire_state(json!({ "version": version, "message": message }));
            frame["namespaceDir"] = json!(self.namespace_dir());
            self.hub.notify(&format!("{NAME}.state"), &frame);
        }
    }

    fn publish_live(&self, message: Value) {
        if self.connected() {
            let frame = json!({ "namespaceDir": self.namespace_dir(), "message": message });
            self.hub.notify(&format!("{NAME}.live"), &frame);
        }
    }

    fn set_compact_proposals(&self, ids: HashSet<String>) {
        self.link.set_compact_proposals(ids);
    }

    fn now(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn new_id(&self) -> String {
        random_uuid()
    }
}

/// `{result: {output}}`, or `{result: {error: {shown, message}}}` for a turn that failed in Node.
fn leader_answer(answer: Result<Value, CallError>) -> Result<String, LeaderFailure> {
    let result = match answer {
        Ok(answer) => answer["result"].clone(),
        Err(CallError::OutcomeUnknown) => return Err(LeaderFailure::Unknown),
        Err(CallError::Failed(message)) => return Err(LeaderFailure::Other(message)),
    };
    if let Some(output) = result["output"].as_str() {
        return Ok(output.to_owned());
    }
    let error = &result["error"];
    let message = error["message"].as_str().unwrap_or_default().to_owned();
    if error["shown"].as_bool() == Some(true) {
        Err(LeaderFailure::Shown(message))
    } else {
        Err(LeaderFailure::Other(message))
    }
}
