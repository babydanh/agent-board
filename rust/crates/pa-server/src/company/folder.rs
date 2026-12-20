//! One open company folder (`WorkspaceCompanyHost` + coordinator state):
//! its durable store and the snapshot projection Node's coordinator answers.
//!
//! Scope: one [`Folder`] per open folder of the registry (per board process);
//! the store is the only writer of that folder's namespace in this process.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pa_domain::company::engine::IdSource;
use pa_domain::company::state::CompanyState;
use pa_domain::company::store::CompanyStore;
use serde_json::{Map, Value, json};

use crate::company::broker::BrokerServer;
use crate::company::error::Failure;
use crate::company::os_fs::OsFs;
use crate::company::ownership::{Ownership, Role};

/// Ids Node mints with `crypto.randomUUID()`: v4 UUIDs from the OS CSPRNG.
#[derive(Debug, Default)]
pub struct CsprngIds;

impl IdSource for CsprngIds {
    fn next_id(&mut self) -> String {
        // getrandom failing means the OS has no entropy source; there is no safe fallback id.
        crate::discovery::random_uuid()
            .unwrap_or_else(|e| panic!("no OS randomness for an id: {e}"))
    }
}

/// The store of one folder.
pub type Store = CompanyStore<OsFs, CsprngIds>;

/// One open folder.
pub struct Folder {
    /// `toPathKey` of the canonical path.
    pub key: String,
    /// Canonical real path (what the board shows and tags messages with).
    pub path: String,
    /// The model catalog read last (Node's per-runtime `hostCatalog`).
    pub catalog: crate::company::omp::CatalogCache,
    store: Mutex<Store>,
    /// This process's owner role for the folder (released when the folder is dropped).
    owner: Option<Ownership>,
    /// The owner broker followers reach the folder through (dropped with the folder).
    broker: std::sync::OnceLock<BrokerServer>,
    /// The write queue and frame sink of the folder's coordinator.
    pub coordinator: crate::company::coordinator::Coordinator,
    /// The folder's live OMP runs and its session-log writer.
    pub runs: crate::company::runs::Runs,
    /// OMP files being opened right now.
    pub resuming: crate::company::chat::Resuming,
}

/// Why a folder another live process owns is not opened (no follower mode under rust yet).
const FOLLOWER_PENDING: &str = "Thư mục này đang do một board khác điều khiển; engine rust chưa theo dõi được thư mục của board khác. Hãy đóng board kia hoặc chạy board với --engine node.";
/// Why the owner broker could not start.
const BROKER_UNAVAILABLE: &str = "Không mở được kênh lệnh cho board khác.";
/// `COMPANY_HOST_COMMANDS` (`companyFollowerProxy.ts`): every name the channel knows.
const FOLLOWER_COMMANDS: [&str; 21] = [
    "company.snapshot",
    "company.modelCatalog",
    "company.prompt.submit",
    "company.contract.decide",
    "company.question.answer",
    "company.session.control",
    "company.session.parkSquad",
    "company.session.rename",
    "company.prompt.cancel",
    "company.omp.sessions",
    "company.session.resume",
    "company.chat.new",
    "company.session.info",
    "company.settings.update",
    "terminal.attach",
    "terminal.write",
    "terminal.resize",
    "terminal.detach",
    "company.events.subscribe",
    "company.events.drain",
    "company.events.unsubscribe",
];

/// A folder whose store is open but not loaded: its canonical path is known, nothing written.
pub struct Prepared {
    store: Store,
}

impl Prepared {
    /// The canonical folder path.
    #[must_use]
    pub fn path(&self) -> &str {
        self.store.workspace_path()
    }

    /// The namespace directory.
    #[must_use]
    pub fn namespace_dir(&self) -> PathBuf {
        self.store.namespace_dir().to_path_buf()
    }

    /// Claims the owner role, then loads the store (a load can repair, so only an owner loads).
    ///
    /// # Errors
    /// `company_follower_pending` when another live process owns the folder; the store's load failure.
    pub fn finish(self) -> Result<Folder, Failure> {
        let mut store = self.store;
        let alive = |pid: u32| crate::engine::pid_alive(pid);
        let role = crate::company::ownership::acquire(store.namespace_dir(), &alive)
            .map_err(|e| Failure::new("company_store_io", e.to_string()))?;
        let Role::Owner(ownership) = role else {
            return Err(Failure::new("company_follower_pending", FOLLOWER_PENDING));
        };
        let owner = Some(ownership);
        store.load()?;
        for skip in store.journal_skips() {
            eprintln!(
                "[Pixel Agents] company journal: skipped change {} of event {} in {} ({})",
                skip.change_index,
                skip.sequence,
                store.workspace_path(),
                skip.reason
            );
        }
        Ok(Folder {
            key: crate::egress::path_key(store.workspace_path()),
            path: store.workspace_path().to_owned(),
            catalog: crate::company::omp::CatalogCache::default(),
            store: Mutex::new(store),
            owner,
            broker: std::sync::OnceLock::new(),
            coordinator: crate::company::coordinator::Coordinator::default(),
            runs: crate::company::runs::Runs::default(),
            resuming: crate::company::chat::Resuming::default(),
        })
    }
}

impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Folder")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl Folder {
    /// Opens and loads the folder's namespace under `home`; journal changes the
    /// Rust types cannot read are logged (Node would replay them).
    ///
    /// # Errors
    /// The store's open or load failure.
    pub fn open(home: &Path, workspace: &str) -> Result<Self, Failure> {
        Self::prepare(home, workspace)?.finish()
    }

    /// Opens the folder's store without loading it.
    ///
    /// # Errors
    /// The store's open failure.
    pub fn prepare(home: &Path, workspace: &str) -> Result<Prepared, Failure> {
        Ok(Prepared {
            store: CompanyStore::open(OsFs, CsprngIds, home, workspace, None)?,
        })
    }

    /// Serves the owner broker for followers (Node's `createCompanyBrokerServer` per owned folder).
    ///
    /// # Errors
    /// `company_broker_unavailable` when the endpoint cannot be bound.
    pub fn serve_broker(self: &Arc<Self>) -> Result<(), Failure> {
        let Some(owner) = &self.owner else {
            return Ok(());
        };
        let refused =
            |e: crate::company::broker::BrokerError| Failure::new(&e.code, BROKER_UNAVAILABLE);
        let namespace = PathBuf::from(self.namespace_dir());
        let endpoint =
            crate::company::broker::endpoint_for(&namespace, owner.nonce()).map_err(refused)?;
        let weak = Arc::downgrade(self);
        let handler: crate::company::broker::Handler = Arc::new(move |command, params| {
            let answer = weak.upgrade().map_or_else(
                || Err("company_owner_unavailable".to_owned()),
                |f| f.answer_follower(&command, &params),
            );
            Box::pin(async move { answer })
        });
        let server = BrokerServer::serve(&endpoint, owner.nonce(), handler).map_err(refused)?;
        let _ = self.broker.set(server);
        Ok(())
    }

    /// The owner's dispatcher (`createCompanyHostDispatcher`) for what the Rust board runs: the
    /// snapshot read. The coordinator's commands answer `company_engine_rust_pending` until it is
    /// ported. `params` is untrusted: the privilege proof is checked before anything else.
    fn answer_follower(&self, command: &str, params: &Value) -> Result<Value, String> {
        if !FOLLOWER_COMMANDS.contains(&command) {
            return Err("company_command_unknown".to_owned());
        }
        let client = params.get("clientId").and_then(Value::as_str);
        if params.get("privileged") != Some(&Value::Bool(true))
            || client.is_none_or(|c| c.is_empty() || c.len() > 128)
        {
            return Err("company_privileged_required".to_owned());
        }
        if command != "company.snapshot" {
            return Err("company_engine_rust_pending".to_owned());
        }
        match params.get("includeDiagnostics") {
            None | Some(Value::Bool(false)) => Ok(json!({ "snapshot": self.snapshot() })),
            Some(Value::Bool(true)) => Err("company_engine_rust_pending".to_owned()),
            Some(_) => Err("company_command_invalid".to_owned()),
        }
    }

    /// The store, locked.
    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `holdsId`: a session, task, contract, question or prompt of this folder.
    #[must_use]
    pub fn holds_id(&self, id: &str) -> bool {
        let store = self.store();
        let state = store.state();
        state.sessions.contains_key(id)
            || state.tasks.contains_key(id)
            || state.contracts.contains_key(id)
            || state.questions.contains_key(id)
            || state.prompts.contains_key(id)
    }

    /// The folder's namespace directory (`store.namespaceDir`), the key of its slice instances.
    #[must_use]
    pub fn namespace_dir(&self) -> String {
        self.store().namespace_dir().to_string_lossy().into_owned()
    }

    /// `sessionFile`: the native session file of a session, when it has one.
    #[must_use]
    pub fn session_file(&self, session_id: &str) -> Option<String> {
        self.store()
            .state()
            .sessions
            .get(session_id)
            .and_then(|s| s.native_session_path.clone())
    }

    /// `nativeSessions`: [native session id, board session id] of every session that has one.
    #[must_use]
    pub fn native_sessions(&self) -> Vec<(String, String)> {
        self.store()
            .state()
            .sessions
            .values()
            .filter_map(|s| Some((s.native_session_id.clone()?, s.id.clone())))
            .collect()
    }

    /// The coordinator's `snapshot()` projection.
    #[must_use]
    pub fn snapshot(&self) -> Value {
        project_snapshot(self.store().state())
    }
}

fn values(map: &Value) -> Vec<Value> {
    map.as_object()
        .map_or_else(Vec::new, |m| m.values().cloned().collect())
}

fn pick(source: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    for key in keys {
        if let Some(value) = source.get(*key) {
            out.insert((*key).to_owned(), value.clone());
        }
    }
    Value::Object(out)
}

/// `CompanyCoordinatorRuntime.snapshot`: prompts without bodies, sessions with
/// their public fields, the rest as stored, usage flattened. Entities come in
/// id order (the Rust state map), Node's come in insertion order.
#[must_use]
pub fn project_snapshot(state: &CompanyState) -> Value {
    let raw = serde_json::to_value(state).unwrap_or(Value::Null);
    let prompts: Vec<Value> = values(&raw["prompts"])
        .iter()
        .map(|p| {
            let mut out = pick(p, &["id", "preview", "createdAt"]);
            out["attachments"] = p.get("attachments").cloned().unwrap_or_else(|| json!([]));
            if let Some(target) = p.get("targetSessionId") {
                out["targetSessionId"] = target.clone();
            }
            out
        })
        .collect();
    let sessions: Vec<Value> = values(&raw["sessions"])
        .iter()
        .map(|s| {
            pick(
                s,
                &[
                    "id",
                    "code",
                    "name",
                    "role",
                    "cwd",
                    "requestedModel",
                    "effectiveModel",
                    "agentId",
                    "runEpoch",
                    "status",
                    "activeTaskId",
                    "lastUsedAt",
                    "contextSnapshot",
                    "insight",
                ],
            )
        })
        .collect();
    let usage: Vec<Value> = values(&raw["usageIndex"])
        .into_iter()
        .flat_map(|records| records.as_array().cloned().unwrap_or_default())
        .collect();
    json!({
        "revision": raw["revision"],
        "settings": raw["settings"],
        "prompts": prompts,
        "contracts": values(&raw["contracts"]),
        "tasks": values(&raw["tasks"]),
        "sessions": sessions,
        "questions": values(&raw["questions"]),
        "quotas": values(&raw["quotas"]),
        "attempts": values(&raw["attempts"]),
        "evidence": values(&raw["evidence"]),
        "reports": values(&raw["reports"]),
        "usage": usage,
    })
}

#[cfg(test)]
mod tests {
    use pa_domain::company::state::create_initial_company_state;

    use super::*;

    #[test]
    fn an_empty_folder_projects_like_node() {
        let snapshot = project_snapshot(&create_initial_company_state("C:/w", None));
        assert_eq!(snapshot["revision"], 0);
        assert_eq!(snapshot["settings"]["workspacePath"], "C:/w");
        for key in [
            "prompts",
            "contracts",
            "tasks",
            "sessions",
            "questions",
            "quotas",
            "attempts",
            "evidence",
            "reports",
            "usage",
        ] {
            assert_eq!(snapshot[key], json!([]), "{key}");
        }
        assert_eq!(
            snapshot["settings"]["roleProfiles"]["worker"]["toolsPolicy"],
            "scoped-write"
        );
    }

    #[test]
    fn csprng_ids_are_v4_uuids() {
        let mut ids = CsprngIds;
        let a = ids.next_id();
        assert!(pa_domain::company::store::is_artifact_id(&a), "{a}");
        assert_ne!(a, ids.next_id());
    }
}
