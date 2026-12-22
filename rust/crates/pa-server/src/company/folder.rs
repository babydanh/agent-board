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
    /// The viewer leases of the runs' terminals.
    pub terminal: crate::company::gateway::Gateway,
    /// What followers may ask of this folder, and the events they drain.
    pub host: crate::company::host::Host,
    /// The verification commands running for this folder's QA sessions.
    pub verifications: crate::company::verify::Verifications,
}

/// Why a folder another live board owns is not opened here as a second writer.
const OWNED_ELSEWHERE: &str = "Thư mục này đang do một board khác điều khiển.";
/// Why the owner broker could not start.
const BROKER_UNAVAILABLE: &str = "Không mở được kênh lệnh cho board khác.";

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
    /// `company_owned_elsewhere` when another live board owns the folder; the store's load failure.
    pub fn finish(self) -> Result<Folder, Failure> {
        self.claim()?
            .map_err(|_| Failure::new("company_owned_elsewhere", OWNED_ELSEWHERE))
    }

    /// Claims the owner role: the loaded folder, or, when another live board owns it, the store
    /// still unloaded (a follower reads artifacts and logs through it, never the state).
    ///
    /// # Errors
    /// The ownership claim's or the store's load failure.
    pub fn claim(self) -> Result<Result<Folder, Store>, Failure> {
        let mut store = self.store;
        let alive = |pid: u32| crate::engine::pid_alive(pid);
        let role = crate::company::ownership::acquire(store.namespace_dir(), &alive)
            .map_err(|e| Failure::new("company_store_io", e.to_string()))?;
        let Role::Owner(ownership) = role else {
            return Ok(Err(store));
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
        Ok(Ok(Folder {
            key: crate::egress::path_key(store.workspace_path()),
            path: store.workspace_path().to_owned(),
            catalog: crate::company::omp::CatalogCache::default(),
            store: Mutex::new(store),
            owner,
            broker: std::sync::OnceLock::new(),
            coordinator: crate::company::coordinator::Coordinator::default(),
            runs: crate::company::runs::Runs::default(),
            resuming: crate::company::chat::Resuming::default(),
            terminal: crate::company::gateway::Gateway::default(),
            host: crate::company::host::Host::default(),
            verifications: crate::company::verify::Verifications::default(),
        }))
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

    /// Serves the owner broker for followers (Node's `createCompanyBrokerServer` per owned folder):
    /// each request goes to the folder's [`crate::company::host::Host`], which runs it on the
    /// paths the `/ws` dispatcher uses (`dist_dir` and `home` as the board's).
    ///
    /// # Errors
    /// `company_broker_unavailable` when the endpoint cannot be bound.
    pub fn serve_broker(self: &Arc<Self>, dist_dir: &Path, home: &Path) -> Result<(), Failure> {
        let Some(owner) = &self.owner else {
            return Ok(());
        };
        let refused =
            |e: crate::company::broker::BrokerError| Failure::new(&e.code, BROKER_UNAVAILABLE);
        let socket_dir = crate::company::broker::socket_dir().map_err(refused)?;
        let endpoint =
            crate::company::broker::endpoint_for(&socket_dir, owner.nonce()).map_err(refused)?;
        let weak = Arc::downgrade(self);
        let (dist_dir, home) = (dist_dir.to_path_buf(), home.to_path_buf());
        let handler: crate::company::broker::Handler = Arc::new(move |command, params| {
            let (folder, dist_dir, home) = (weak.upgrade(), dist_dir.clone(), home.clone());
            Box::pin(async move {
                let Some(folder) = folder else {
                    return Err("company_owner_unavailable".to_owned());
                };
                let env = crate::company::core::Env {
                    dist_dir: &dist_dir,
                    home: &home,
                };
                folder.host.answer(&folder, env, &command, &params).await
            })
        });
        let server = BrokerServer::serve(&endpoint, owner.nonce(), handler).map_err(refused)?;
        let _ = self.broker.set(server);
        Ok(())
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
