//! The projects engine (task 3.6, design §12b.2): the write and command side of the Node projects
//! family behind one entry point, `handle`, answering each of the 17 `PROJECT_REQUEST_TYPES` of
//! `handler.ts` with the replies Node's privileged path sends, plus the runtime hooks of
//! `projectRuntime.ts` (`prepareWorktree`, `refreshSettings`, `warm`) and the session nodes
//! `httpServer.ts`'s `agentSessions` builds. One engine per host process; no statics.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::fleet::Fleet;
use crate::herdr::Herdr;
use crate::ledger::Ledger;

use super::error::ProjectError;
use super::ports::{NodePorts, ReplySink};
use super::reads::ProjectReads;
use super::replies::{is_project_request, request_failure, request_id, text};
use super::runner::ProcessRunner;
use super::settings::{SettingsFile, resolve};
use super::source::{EngineSource, LedgerLink, Reach};
use super::tree::{TreeNode, TreeRequest, TreeSnapshot, build_tree, herdr_project_sessions};

/// How long a tree request waits for the full build before sending the quick one first.
const QUICK_TREE_WAIT: Duration = Duration::from_millis(300);
pub(crate) const NO_TREE: &str = "Không thể tải cây Project vì dữ liệu phiên chưa được kết nối.";

/// The services the engine reads besides the home folder; a missing one disables what needs it.
#[derive(Default)]
pub(crate) struct EngineDeps {
    pub(crate) herdr: Option<Arc<Herdr>>,
    pub(crate) ledger: Option<Arc<Ledger>>,
    pub(crate) fleet: Option<Arc<Fleet>>,
}

/// The projects engine of one host process.
pub(crate) struct ProjectsEngine {
    pub(super) home: PathBuf,
    pub(super) reads: ProjectReads,
    pub(super) settings: SettingsFile,
    pub(super) link: Option<LedgerLink>,
    pub(super) herdr: Option<Arc<Herdr>>,
    pub(super) fleet: Option<Arc<Fleet>>,
    pub(super) runner: ProcessRunner,
}

/// One `handle` call: what it answers and where.
pub(crate) struct Call<'a> {
    pub(crate) ports: &'a dyn NodePorts,
    pub(crate) sink: &'a dyn ReplySink,
    pub(crate) msg: &'a Value,
    pub(crate) request_id: String,
}

impl Call<'_> {
    pub(crate) fn send(&self, reply: Value) {
        self.sink.send(reply);
    }

    /// The reply with this request's id (`{ ...result, requestId }`).
    pub(crate) fn send_with_id(&self, mut reply: Value) {
        if let Some(object) = reply.as_object_mut() {
            object.insert("requestId".to_owned(), json!(self.request_id));
        }
        self.sink.send(reply);
    }
}

impl ProjectsEngine {
    /// The engine over the store, settings and transcripts under `home`.
    pub(crate) fn new(home: &Path, deps: EngineDeps) -> Self {
        Self::with_env(home, deps, Vec::new())
    }

    /// Test seam: `env` is set on every program the engine runs (an isolated git config).
    pub(crate) fn with_env(home: &Path, deps: EngineDeps, env: Vec<(String, String)>) -> Self {
        Self {
            home: home.to_path_buf(),
            reads: ProjectReads::new(home),
            settings: SettingsFile::for_home(home),
            link: deps
                .ledger
                .map(|ledger| LedgerLink::new(ledger, env.clone())),
            herdr: deps.herdr,
            fleet: deps.fleet,
            runner: ProcessRunner { env },
        }
    }

    /// `handleProjectMessage` on a privileged socket: answers a project request through `sink`.
    /// Any other message is not claimed and gets no reply.
    pub(crate) async fn handle(&self, ports: &dyn NodePorts, msg: Value, sink: &dyn ReplySink) {
        let kind = text(&msg, "type").unwrap_or_default();
        if !is_project_request(kind) {
            return;
        }
        let call = Call {
            ports,
            sink,
            msg: &msg,
            request_id: request_id(&msg),
        };
        if let Err(error) = self.dispatch(kind, &call).await {
            sink.send(request_failure(
                &msg,
                &call.request_id,
                error.user_message(),
            ));
        }
    }

    async fn dispatch(&self, kind: &str, call: &Call<'_>) -> Result<(), ProjectError> {
        match kind {
            "projectTreeRequest" => {
                self.link
                    .as_ref()
                    .ok_or_else(|| ProjectError::user(NO_TREE))?;
                self.send_tree(call, false).await
            }
            "projectNodeCreate" | "projectNodeUpdate" | "projectNodeDelete" | "projectNodeMove" => {
                self.node_command(kind, call).await
            }
            "projectDiffRequest" => self.diff(call).await,
            "projectComment" => self.comment(call).await,
            "projectSettingsRequest" => self.settings_request(call).await,
            "projectSettingsSet" | "projectSettingsClear" => self.settings_change(kind, call).await,
            "projectSessionStart" => self.session_start(call).await,
            "projectSessionStop" => self.session_stop(call),
            "projectSessionWake" => self.session_wake(call).await,
            "projectStoppedRequest" => self.stopped(call).await,
            "projectImageSave" => self.image_save(call).await,
            "projectMergePreviewRequest" => self.merge_preview(call).await,
            _ => self.branch_compare(call).await,
        }
    }

    /// `createPrepareWorktree`: runs the folder's effective `worktreePrepare` in a new worktree.
    pub(crate) async fn prepare_worktree(
        &self,
        ports: &dyn NodePorts,
        folder: &str,
        _repo: &str,
        worktree: &str,
    ) -> Result<(), ProjectError> {
        let Some(script) = self.prepare_for_folder(ports, folder).await? else {
            return Ok(());
        };
        let (argv, timeout) = super::session_start::prepare_argv(&script);
        if argv.is_empty() {
            return Err(ProjectError::plain("Script chuẩn bị worktree đang trống."));
        }
        let result = super::runner::Runner::run(&self.runner, &argv, worktree, timeout).await;
        if result.ok {
            return Ok(());
        }
        let detail = match (result.timed_out, super::text::js_trim(&result.stderr)) {
            (true, _) => "đã hết thời gian".to_owned(),
            (false, "") => format!("mã {}", result.code.unwrap_or(1)),
            (false, stderr) => stderr.to_owned(),
        };
        Err(ProjectError::Plain(detail))
    }

    /// `effectivePrepareFor`: the `worktreePrepare` of the folder node at `folder`, if any.
    async fn prepare_for_folder(
        &self,
        ports: &dyn NodePorts,
        folder: &str,
    ) -> Result<Option<Value>, ProjectError> {
        let key = crate::ledger::text::path_key(folder);
        let nodes = self.runtime_tree(ports).await?.nodes;
        let Some(id) = nodes
            .iter()
            .filter(|node| node.text("kind") == Some("folder"))
            .find(|node| {
                node.text("path")
                    .is_some_and(|path| crate::ledger::text::path_key(path) == key)
            })
            .and_then(|node| node.text("id"))
        else {
            return Ok(None);
        };
        self.effective_prepare(ports, &nodes, id).await
    }

    /// The effective `worktreePrepare` of a node (`resolveProjectSettings(nodeId).worktreePrepare`).
    pub(super) async fn effective_prepare(
        &self,
        ports: &dyn NodePorts,
        nodes: &[TreeNode],
        node_id: &str,
    ) -> Result<Option<Value>, ProjectError> {
        let targets = ports.folder_settings().await?;
        let resolved = resolve(&self.settings, nodes, Some(&json!(node_id)), &targets).await?;
        Ok(resolved.values.get("worktreePrepare").cloned())
    }

    /// `refreshProjectSettings` over the runtime's tree: every open folder's scheduler gets its
    /// inherited values again.
    pub(crate) async fn refresh_settings(&self, ports: &dyn NodePorts) -> Result<(), ProjectError> {
        let nodes = self.runtime_tree(ports).await?.nodes;
        super::settings::apply_effective(&self.settings, &nodes, ports).await
    }

    /// `warm`: reads every folder's repos once so the first board open finds git scans cached.
    pub(crate) async fn warm(&self, ports: &dyn NodePorts) {
        let Some(link) = &self.link else {
            return;
        };
        let source = self.source(link, ports, Reach::Warm);
        let _ = build_tree(
            &self.reads.store,
            &self.reads.caches,
            &source,
            &TreeRequest::default(),
        )
        .await;
    }

    /// `agentSessions`' tree: folders and their sessions, with agents and herdr panes, as JSON nodes.
    pub(crate) async fn session_nodes(
        &self,
        ports: &dyn NodePorts,
    ) -> Result<Vec<Value>, ProjectError> {
        let link = self
            .link
            .as_ref()
            .ok_or_else(|| ProjectError::user(NO_TREE))?;
        let source = self.source(link, ports, Reach::AgentSessions);
        let request = TreeRequest {
            sessions_only: true,
            ..self.tree_request(ports)
        };
        let tree = build_tree(&self.reads.store, &self.reads.caches, &source, &request).await?;
        Ok(tree.nodes.iter().map(node_value).collect())
    }

    pub(super) fn source<'a>(
        &'a self,
        link: &'a LedgerLink,
        ports: &dyn NodePorts,
        reach: Reach,
    ) -> EngineSource<'a> {
        EngineSource {
            link,
            facts: &self.reads.facts,
            replica: reach.board().then(|| ports.replica()),
            reach,
        }
    }

    /// The board agents and herdr panes a tree shows (`context.agents`, `context.herdrSessions`).
    pub(super) fn tree_request(&self, ports: &dyn NodePorts) -> TreeRequest {
        let roster = self.herdr.as_ref().map(|herdr| herdr.roster());
        TreeRequest {
            agents: ports.replica().agents.clone(),
            herdr_sessions: herdr_project_sessions(roster.as_ref()),
            sessions_only: false,
        }
    }

    /// The handler's `buildTree`: the full tree, shared with any build of the last 3 s.
    pub(super) async fn full_tree(
        &self,
        ports: &dyn NodePorts,
    ) -> Result<Arc<TreeSnapshot>, ProjectError> {
        let link = self
            .link
            .as_ref()
            .ok_or_else(|| ProjectError::user(NO_TREE))?;
        let source = self.source(link, ports, Reach::Full);
        self.reads.tree(&source, &self.tree_request(ports)).await
    }

    /// The runtime tree's nodes (`effectiveSettings` of the session services).
    pub(super) async fn runtime_nodes(
        &self,
        ports: &dyn NodePorts,
    ) -> Result<Vec<TreeNode>, ProjectError> {
        Ok(self.runtime_tree(ports).await?.nodes)
    }

    /// `projectRuntime`'s `loadTree`: Project, group and folder nodes, no git scan.
    async fn runtime_tree(&self, ports: &dyn NodePorts) -> Result<TreeSnapshot, ProjectError> {
        let link = self
            .link
            .as_ref()
            .ok_or_else(|| ProjectError::user(NO_TREE))?;
        let source = self.source(link, ports, Reach::Runtime);
        let request = TreeRequest {
            sessions_only: true,
            ..TreeRequest::default()
        };
        build_tree(&self.reads.store, &self.reads.caches, &source, &request).await
    }

    /// `sendTreeSnapshot`: the full tree, or first a quick folders-and-sessions one when the full
    /// build is not ready within 300 ms. `fresh` drops a reused build: after a change it would
    /// show the tree from before it. Without a ledger nothing is sent.
    pub(super) async fn send_tree(&self, call: &Call<'_>, fresh: bool) -> Result<(), ProjectError> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        if fresh {
            self.reads.forget();
        }
        let source = self.source(link, call.ports, Reach::Full);
        let request = self.tree_request(call.ports);
        let full = self.reads.tree(&source, &request);
        tokio::pin!(full);
        let early = tokio::select! {
            built = &mut full => Some(built),
            () = tokio::time::sleep(QUICK_TREE_WAIT) => None,
        };
        let built = if let Some(built) = early {
            built?
        } else {
            let (quick, done) =
                race_quick(self.reads.quick_tree(&source, &request), &mut full).await;
            call.send(tree_reply(&call.request_id, &quick?.nodes, true));
            match done {
                Some(built) => built?,
                None => full.await?,
            }
        };
        call.send(tree_reply(&call.request_id, &built.nodes, false));
        Ok(())
    }
}

/// Waits for the quick build while the full one keeps running; the full one's result if it
/// finished first (it is sent after the quick one all the same).
async fn race_quick<Q, F, T, U>(quick: Q, full: &mut std::pin::Pin<&mut F>) -> (T, Option<U>)
where
    Q: std::future::Future<Output = T>,
    F: std::future::Future<Output = U>,
{
    tokio::pin!(quick);
    let mut done = None;
    loop {
        tokio::select! {
            built = &mut quick => return (built, done),
            built = full.as_mut(), if done.is_none() => done = Some(built),
        }
    }
}

fn node_value(node: &TreeNode) -> Value {
    serde_json::to_value(node).unwrap_or(Value::Null)
}

fn tree_reply(request_id: &str, nodes: &[TreeNode], partial: bool) -> Value {
    let nodes: Vec<Value> = nodes.iter().map(node_value).collect();
    let mut reply =
        json!({ "type": "projectTreeSnapshot", "requestId": request_id, "nodes": nodes });
    if partial && let Some(object) = reply.as_object_mut() {
        object.insert("partial".to_owned(), json!(true));
    }
    reply
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::race_quick;

    #[tokio::test]
    async fn the_quick_tree_should_go_first_even_when_the_full_one_is_ready() {
        let full = async { 2 };
        tokio::pin!(full);
        let quick = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            1
        };
        assert_eq!(race_quick(quick, &mut full).await, (1, Some(2)));
        let slow = async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            2
        };
        tokio::pin!(slow);
        assert_eq!(race_quick(async { 1 }, &mut slow).await, (1, None));
    }
}
