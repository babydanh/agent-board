//! `CompanyWorkspaceRegistry`: the open company folders, the active one,
//! the recent list and display names, and the `companyWorkspaces` list the
//! board shows (`server/src/company/workspaceRegistry.ts`).
//!
//! Scope: one [`Registry`] per board process. Opens, ensures and forgets run
//! one at a time (Node's promise queue), the folder map is read at any time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_rpc::BoxFuture;
use serde_json::{Value, json};

use crate::company::config;
use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::follower::{Follower, Followers};
use crate::egress::{CompanyViewSource, path_key};

/// `COMPANY_WORKSPACE_PUSH_REQUEST_ID`: the correlation id of a pushed snapshot.
pub const PUSH_REQUEST_ID: &str = "00000000-0000-4000-8000-000000000000";
/// `COMPANY_WORKSPACE_SESSION_LIMIT`.
const SESSION_LIMIT: usize = 100;
/// `COMPANY_WORKSPACE_COUNT_DEBOUNCE_MS`: a burst of folder frames collapses into one recount.
const COUNT_DEBOUNCE: Duration = Duration::from_millis(250);
/// `COMPANY_WORKSPACE_PRESENCE_CHECK_MS`: how often the list re-checks its folders are on disk.
const PRESENCE_CHECK: Duration = Duration::from_secs(5);

/// Where registry pushes go (the front door's egress-gated broadcast).
pub type Broadcast = Arc<dyn Fn(&Value) + Send + Sync>;

/// What runs beside a folder while it is open (Node's `openHost` and the host's `dispose`):
/// its work items and squad.
pub trait FolderLife: Send + Sync {
    /// The folder opened; an error refuses the open.
    fn opened(&self, folder: Arc<Folder>) -> BoxFuture<Result<(), Failure>>;
    /// The folder closed.
    fn closed(&self, folder: Arc<Folder>) -> BoxFuture<()>;
    /// The set of open folders changed (`onFoldersChanged`), before the list is broadcast.
    fn folders_changed(&self, open_paths: Vec<String>);
    /// The folder's coordinator committed (`companyStateChanged`, `workspaceCompanyHost.ts:1102`).
    fn state_changed(&self, _namespace_dir: &str) {}
}

/// A folder of the list: opened here, or followed through the board that owns it.
#[derive(Debug, Clone)]
pub enum Opened {
    /// This board owns the folder.
    Owned(Arc<Folder>),
    /// Another live board owns it (`openFollowerCompanyHost`).
    Followed(Arc<Follower>),
}

impl Opened {
    /// The canonical folder path.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Owned(folder) => &folder.path,
            Self::Followed(follower) => &follower.path,
        }
    }

    /// The owner's projection: the folder's own, or the last one the follower polled.
    #[must_use]
    pub fn snapshot(&self) -> Option<Value> {
        match self {
            Self::Owned(folder) => Some(folder.snapshot()),
            Self::Followed(follower) => follower.snapshot(),
        }
    }
}

#[derive(Default)]
struct State {
    folders: Vec<Arc<Folder>>,
    active: Option<String>,
    last_published: Option<String>,
    last_open: Option<Vec<String>>,
}

/// The folder list of one board.
pub struct Registry {
    home: PathBuf,
    state: Mutex<State>,
    queue: tokio::sync::Mutex<()>,
    broadcast: Broadcast,
    life: std::sync::OnceLock<Arc<dyn FolderLife>>,
    /// A recount is scheduled (`recountTimer !== undefined`).
    recount_armed: AtomicBool,
    /// One publish at a time: the timers publish beside the queue, and an older list must
    /// not go out after a newer one.
    publish_turn: Mutex<()>,
    /// `dist/` of the board, for the commands followers send (set once at boot).
    dist_dir: std::sync::OnceLock<PathBuf>,
    /// The folders another live board owns, followed (scope: per board process).
    followers: Followers,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

fn workspace_refused(message: String) -> Failure {
    Failure::new("workspace_invalid", message)
}

/// `resolveFolder` of `workspaceRegistry.ts`: the canonical folder, or Node's refusal.
fn resolve_folder(input: &str) -> Result<PathBuf, Failure> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(workspace_refused("Cần chọn một thư mục để mở.".to_owned()));
    }
    let requested = std::path::absolute(trimmed).unwrap_or_else(|_| PathBuf::from(trimmed));
    let shown = requested.to_string_lossy().into_owned();
    let meta = std::fs::metadata(&requested)
        .map_err(|_| workspace_refused(format!("Không tìm thấy thư mục: {shown}")))?;
    if !meta.is_dir() {
        return Err(workspace_refused(format!(
            "Đường dẫn không phải là thư mục: {shown}"
        )));
    }
    Ok(requested)
}

fn rank(status: &str) -> u8 {
    match status {
        "waiting_input" => 0,
        "starting" | "busy" => 1,
        _ => 2,
    }
}

/// `countCompanyWork`: (working, waiting).
fn work_counts(snapshot: &Value) -> (usize, usize) {
    let list = |key: &str| snapshot[key].as_array().cloned().unwrap_or_default();
    let status = |v: &Value, s: &str| v["status"].as_str() == Some(s);
    let sessions = list("sessions");
    let working = sessions
        .iter()
        .filter(|s| rank(s["status"].as_str().unwrap_or("")) == 1)
        .count();
    let waiting = sessions
        .iter()
        .filter(|s| status(s, "waiting_input"))
        .count()
        + list("questions")
            .iter()
            .filter(|q| status(q, "pending"))
            .count()
        + list("contracts")
            .iter()
            .filter(|c| status(c, "awaiting_approval"))
            .count();
    (working, waiting)
}

/// `companyWorkspaceSessions`.
fn workspace_sessions(snapshot: &Value) -> Vec<Value> {
    let mut sessions: Vec<Value> = snapshot["sessions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s["status"].as_str() != Some("archived"))
        .collect();
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned();
    sessions.sort_by(|a, b| {
        rank(a["status"].as_str().unwrap_or(""))
            .cmp(&rank(b["status"].as_str().unwrap_or("")))
            .then_with(|| natural_cmp(&text(a, "code"), &text(b, "code")))
            .then_with(|| text(a, "id").cmp(&text(b, "id")))
    });
    sessions
        .into_iter()
        .take(SESSION_LIMIT)
        .map(|s| json!({ "id": s["id"], "code": s["code"], "name": s["name"], "role": s["role"], "status": s["status"] }))
        .collect()
}

/// `localeCompare(.., 'en', { numeric: true })` for session codes such as `S2` / `S10`.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| {
        let digits = s.trim_start_matches(|c: char| !c.is_ascii_digit());
        let prefix = &s[..s.len() - digits.len()];
        (prefix.to_lowercase(), digits.parse::<u64>().ok())
    };
    split(a).cmp(&split(b)).then_with(|| a.cmp(b))
}

impl Registry {
    /// An empty registry over `home`'s config and company namespaces.
    #[must_use]
    pub fn new(home: PathBuf, broadcast: Broadcast) -> Self {
        Self {
            state: Mutex::default(),
            queue: tokio::sync::Mutex::new(()),
            broadcast,
            life: std::sync::OnceLock::new(),
            recount_armed: AtomicBool::new(false),
            publish_turn: Mutex::new(()),
            dist_dir: std::sync::OnceLock::new(),
            followers: Followers::with_home(home.clone()),
            home,
        }
    }

    /// Sets `dist/` of the board (once, before the first open).
    pub fn set_dist_dir(&self, dist_dir: PathBuf) {
        let _ = self.dist_dir.set(dist_dir);
    }

    fn dist_dir(&self) -> PathBuf {
        self.dist_dir.get().cloned().unwrap_or_default()
    }

    /// Re-publishes the list every 5 s, so a folder removed while open shows as missing
    /// without waiting for work (`workspaceRegistry.ts:209-214`). Ends with the registry.
    pub fn watch_presence(registry: &Arc<Self>) {
        let weak = Arc::downgrade(registry);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(PRESENCE_CHECK);
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(registry) = weak.upgrade() else {
                    break;
                };
                registry.publish();
            }
        });
    }

    /// `scheduleRecount` (`workspaceRegistry.ts:487-494`): the first folder frame starts a
    /// 250 ms window, later frames inside it ride along, then the list is re-published.
    pub fn schedule_recount(registry: &Arc<Self>) {
        if registry.recount_armed.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(registry);
        tokio::spawn(async move {
            tokio::time::sleep(COUNT_DEBOUNCE).await;
            if let Some(registry) = weak.upgrade() {
                registry.recount_armed.store(false, Ordering::Release);
                registry.publish();
            }
        });
    }

    /// Sets what runs beside each open folder (once, before the first open).
    pub fn set_life(&self, life: Arc<dyn FolderLife>) {
        let _ = self.life.set(life);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The home the namespaces live under.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The active folder.
    #[must_use]
    pub fn active(&self) -> Option<Arc<Folder>> {
        let state = self.state();
        let key = state.active.as_ref()?;
        state.folders.iter().find(|f| &f.key == key).cloned()
    }

    /// The open folder at `workspace` (any spelling).
    #[must_use]
    pub fn folder_for(&self, workspace: &str) -> Option<Arc<Folder>> {
        let key = path_key(workspace);
        self.state().folders.iter().find(|f| f.key == key).cloned()
    }

    /// The open folder holding `id`.
    #[must_use]
    pub fn folder_holding(&self, id: &str) -> Option<Arc<Folder>> {
        self.state()
            .folders
            .iter()
            .find(|f| f.holds_id(id))
            .cloned()
    }

    /// Every open folder, in open order.
    #[must_use]
    pub fn open_folders(&self) -> Vec<Arc<Folder>> {
        self.state().folders.clone()
    }

    /// The followed folders.
    #[must_use]
    pub fn followers(&self) -> &Followers {
        &self.followers
    }

    /// Every followed folder, by path (a stable list order).
    fn followed(&self) -> Vec<Arc<Follower>> {
        let mut all = self.followers.all();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        all
    }

    /// The active folder, owned or followed.
    #[must_use]
    pub fn active_target(&self) -> Option<Opened> {
        let key = self.state().active.clone()?;
        if let Some(folder) = self.active() {
            return Some(Opened::Owned(folder));
        }
        self.followers.get(&key).map(Opened::Followed)
    }

    /// `entries()`: open folders first, then recent ones that still exist.
    #[must_use]
    pub fn entries(&self) -> Vec<Value> {
        let names = config::names(&self.home);
        let (folders, active) = {
            let state = self.state();
            (state.folders.clone(), state.active.clone())
        };
        let followed = self.followed();
        let open: Vec<(String, Value)> = folders
            .iter()
            .map(|f| (f.path.clone(), f.snapshot()))
            .chain(
                followed
                    .iter()
                    .map(|f| (f.path.clone(), f.snapshot().unwrap_or_else(|| json!({})))),
            )
            .collect();
        let mut out = Vec::new();
        for (path, snapshot) in &open {
            let (working, waiting) = work_counts(snapshot);
            let mut entry = json!({ "path": path });
            if let Some(name) = config::name_for(&names, path) {
                entry["name"] = json!(name);
            }
            entry["active"] = json!(active.as_deref() == Some(path_key(path).as_str()));
            entry["open"] = json!(true);
            entry["working"] = json!(working);
            entry["waiting"] = json!(waiting);
            if !Path::new(path).is_dir() {
                entry["missing"] = json!(true);
            }
            entry["sessions"] = Value::from(workspace_sessions(snapshot));
            out.push(entry);
        }
        for recent in config::recents(&self.home) {
            let key = path_key(&recent);
            if open.iter().any(|(p, _)| path_key(p) == key) || !Path::new(&recent).is_dir() {
                continue;
            }
            let mut entry = json!({ "path": recent });
            if let Some(name) = config::name_for(&names, &recent) {
                entry["name"] = json!(name);
            }
            entry["active"] = json!(false);
            entry["open"] = json!(false);
            entry["working"] = json!(0);
            entry["waiting"] = json!(0);
            out.push(entry);
        }
        out
    }

    /// `publishWorkspaces`: broadcasts the list when it changed.
    pub fn publish(&self) {
        let _turn = self
            .publish_turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let open: Vec<String> = self.open_folders().iter().map(|f| f.path.clone()).collect();
        let changed = {
            let mut state = self.state();
            let changed = state.last_open.as_ref() != Some(&open);
            state.last_open = Some(open.clone());
            changed
        };
        if changed && let Some(life) = self.life.get() {
            life.folders_changed(open);
        }
        let workspaces = self.entries();
        let text = serde_json::to_string(&workspaces).unwrap_or_default();
        {
            let mut state = self.state();
            if state.last_published.as_deref() == Some(text.as_str()) {
                return;
            }
            state.last_published = Some(text);
        }
        (self.broadcast)(&json!({ "type": "companyWorkspaces", "workspaces": workspaces }));
    }

    /// The folder's coordinator frames go out tagged with the folder (`receive`,
    /// `workspaceRegistry.ts:472-483`); a state change first reaches what runs beside the folder.
    fn bind_coordinator(&self, folder: &Arc<Folder>) {
        let broadcast = Arc::clone(&self.broadcast);
        let life = self.life.get().cloned();
        let (path, dir) = (folder.path.clone(), folder.namespace_dir());
        // Weak: the sink lives in the folder.
        let owner = Arc::downgrade(folder);
        folder
            .coordinator
            .set_sink(Arc::new(move |message: &Value| {
                if message.get("type").and_then(Value::as_str) == Some("companyStateChanged")
                    && let Some(life) = &life
                {
                    life.state_changed(&dir);
                }
                // Followers drain the owner's frames untagged; they tag them with the folder. A
                // terminal frame goes to the session's one viewer only.
                let folder = owner.upgrade();
                let (local, remote) = folder
                    .as_ref()
                    .map_or((true, false), |f| f.host.route(message));
                if remote && let Some(folder) = &folder {
                    folder.host.publish(message);
                }
                if !local {
                    return;
                }
                let mut frame = message.clone();
                frame["workspacePath"] = json!(path);
                broadcast(&frame);
            }));
    }

    fn push_snapshot(&self, opened: &Opened) {
        let Some(snapshot) = opened.snapshot() else {
            return;
        };
        (self.broadcast)(&json!({
            "type": "companySnapshot",
            "requestId": PUSH_REQUEST_ID,
            "snapshot": snapshot,
            "workspacePath": opened.path(),
        }));
    }

    /// `openFollowerCompanyHost`: the folder another live board owns, followed.
    async fn follow(&self, path: &str, namespace: &Path) -> Result<Opened, Failure> {
        let sink = Arc::clone(&self.broadcast);
        let follower = self.followers.follow(path, namespace, sink).await?;
        Ok(Opened::Followed(follower))
    }

    /// Opens a folder not open yet (callers hold the queue), with what runs beside it; a folder
    /// another live board owns is followed instead.
    async fn open_folder(&self, requested: &Path) -> Result<Opened, Failure> {
        let shown = requested.to_string_lossy().into_owned();
        let refused = |error: Failure| {
            Failure::new(
                "workspace_open_failed",
                format!(
                    "Không mở được thư mục công ty: {shown}. {}",
                    error.message.unwrap_or_default()
                ),
            )
        };
        let prepared = Folder::prepare(&self.home, &shown).map_err(refused)?;
        if let Some(existing) = self.folder_for(prepared.path()) {
            return Ok(Opened::Owned(existing));
        }
        let (path, namespace) = (prepared.path().to_owned(), prepared.namespace_dir());
        if let Some(follower) = self.followers.get(&path) {
            if crate::company::follower::owned_elsewhere(&namespace) {
                return Ok(Opened::Followed(follower));
            }
            // Its owner is gone: this board may own the folder now.
            self.followers.forget(&path).await;
        }
        // The owner claim can wait out a torn descriptor (std sleep): off the async workers.
        let claimed = tokio::task::spawn_blocking(move || prepared.claim())
            .await
            .unwrap_or_else(|e| Err(Failure::new("company_store_io", e.to_string())));
        let folder = match claimed.map_err(refused)? {
            Ok(folder) => Arc::new(folder),
            Err(_unloaded) => return self.follow(&path, &namespace).await.map_err(refused),
        };
        folder.runs.bind(&folder);
        folder
            .serve_broker(&self.dist_dir(), &self.home)
            .map_err(refused)?;
        self.bind_coordinator(&folder);
        if let Some(life) = self.life.get() {
            life.opened(Arc::clone(&folder)).await.map_err(refused)?;
        }
        // Node commits the reconciliation in the first dispatch pass after start: before any command.
        crate::company::coordinator::recover(&folder);
        // Node's `onStarted`: the first dispatch pass (it seeds the verification profiles); the
        // park sweep runs from here.
        folder.runs.request_dispatch(None);
        crate::company::sweep::start_park_sweep(&folder, crate::company::sweep::PARK_SWEEP);
        self.state().folders.push(Arc::clone(&folder));
        Ok(Opened::Owned(folder))
    }

    /// `open`: opens (or finds) the folder, remembers it and makes it active.
    ///
    /// # Errors
    /// `workspace_invalid` or `workspace_open_failed` with Node's message.
    pub async fn open(&self, workspace: &str) -> Result<Opened, Failure> {
        let _turn = self.queue.lock().await;
        let requested = resolve_folder(workspace)?;
        let opened = match self.folder_for(&requested.to_string_lossy()) {
            Some(folder) => Opened::Owned(folder),
            None => self.open_folder(&requested).await?,
        };
        config::remember(&self.home, opened.path());
        self.state().active = Some(path_key(opened.path()));
        self.publish();
        self.push_snapshot(&opened);
        Ok(opened)
    }

    /// `ensure`: the open folder at `workspace`, opened (not activated) when it is not.
    ///
    /// # Errors
    /// As [`Registry::open`].
    pub async fn ensure(&self, workspace: &str) -> Result<Opened, Failure> {
        let _turn = self.queue.lock().await;
        let requested = resolve_folder(workspace)?;
        if let Some(folder) = self.folder_for(&requested.to_string_lossy()) {
            return Ok(Opened::Owned(folder));
        }
        let opened = self.open_folder(&requested).await?;
        self.publish();
        self.push_snapshot(&opened);
        Ok(opened)
    }

    /// `forget`: off the recent list, closed when open and idle.
    ///
    /// # Errors
    /// `workspace_busy` while the folder has work; `company_command_failed` when the list cannot be saved.
    pub async fn forget(&self, workspace: &str) -> Result<(), Failure> {
        let _turn = self.queue.lock().await;
        let open = self.folder_for(workspace);
        let followed = self.followers.get(workspace);
        let snapshot = match (&open, &followed) {
            (Some(folder), _) => Some(folder.snapshot()),
            (None, Some(remote)) => remote.snapshot(),
            (None, None) => None,
        };
        if let Some(snapshot) = &snapshot {
            let (working, waiting) = work_counts(snapshot);
            if working > 0 || waiting > 0 {
                return Err(Failure::new(
                    "workspace_busy",
                    "Thư mục này còn phiên đang chạy hoặc đang chờ bạn. Hãy xử lý xong rồi gỡ.",
                ));
            }
        }
        if !config::forget(&self.home, workspace) {
            return Err(Failure::new(
                "company_command_failed",
                "Không lưu được danh sách thư mục.",
            ));
        }
        if let Some(follower) = followed {
            let key = path_key(&follower.path);
            {
                let mut state = self.state();
                if state.active.as_deref() == Some(key.as_str()) {
                    state.active = None;
                }
            }
            // The owner's work keeps running; this board only stops following it.
            self.followers.forget(&follower.path).await;
        }
        if let Some(folder) = open {
            {
                let mut state = self.state();
                state.folders.retain(|f| f.key != folder.key);
                if state.active.as_deref() == Some(folder.key.as_str()) {
                    state.active = None;
                }
            }
            // Followers are refused from here on; every live run stops before the folder goes.
            folder.host.dispose();
            // A verification still running must not outlive the folder that authorized it.
            folder.verifications.abort_all();
            folder.runs.close(&folder).await;
            if let Some(life) = self.life.get() {
                life.closed(folder).await;
            }
        }
        self.publish();
        Ok(())
    }

    /// `setFolderName`.
    ///
    /// # Errors
    /// `company_command_failed` when the name cannot be saved.
    pub fn set_name(&self, canonical: &str, name: Option<&str>) -> Result<(), Failure> {
        if !config::set_name(&self.home, canonical, name) {
            return Err(Failure::new(
                "company_command_failed",
                "Không lưu được tên thư mục.",
            ));
        }
        self.publish();
        Ok(())
    }
}

impl CompanyViewSource for Registry {
    fn active_path(&self) -> Option<String> {
        self.active_target().map(|t| t.path().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_codes_sort_numerically() {
        assert_eq!(natural_cmp("S2", "S10"), std::cmp::Ordering::Less);
        assert_eq!(natural_cmp("S10", "S9"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn waiting_counts_sessions_questions_and_contracts() {
        let snapshot = json!({
            "sessions": [{ "status": "busy" }, { "status": "waiting_input" }, { "status": "idle" }],
            "questions": [{ "status": "pending" }],
            "contracts": [{ "status": "awaiting_approval" }, { "status": "approved" }],
        });
        assert_eq!(work_counts(&snapshot), (1, 3));
    }

    // TC-COORD-RECOVER-02: a folder opens with what a dead board left running recorded, and its
    // coordinator frames go out tagged with the folder.
    #[tokio::test]
    async fn an_opened_folder_recovers_and_tags_its_state_changes() {
        let root = std::env::temp_dir().join(format!("pa-registry-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, workspace) = (root.join("home"), root.join("ws"));
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&workspace).expect("workspace");
        let id = "11111111-1111-4111-8111-111111111111";
        {
            let folder = Folder::open(&home, &workspace.to_string_lossy()).expect("seed open");
            let session = json!({
                "entity": "session", "op": "put", "id": id, "value": {
                    "id": id, "code": "S1", "name": "S1", "role": "worker", "workstreamId": "w",
                    "workspaceKey": "k", "requestedModel": "m", "runEpoch": 1, "status": "busy",
                    "lastUsedAt": "2026-01-01T00:00:00.000Z"
                }
            });
            let change = serde_json::from_value(session).expect("change");
            crate::company::coordinator::commit(&folder, vec![change]).expect("seed");
        }
        let sent = Arc::new(Mutex::new(Vec::<Value>::new()));
        let seen = Arc::clone(&sent);
        let broadcast: Broadcast =
            Arc::new(move |m: &Value| seen.lock().expect("sent").push(m.clone()));
        let registry = Registry::new(home, broadcast);
        let Ok(Opened::Owned(folder)) = registry.open(&workspace.to_string_lossy()).await else {
            panic!("owned");
        };
        assert_eq!(
            serde_json::to_value(folder.store().state().sessions[id].status).expect("status"),
            "crashed"
        );
        let sent = sent.lock().expect("sent");
        let changed = sent
            .iter()
            .find(|m| m["type"] == "companyStateChanged")
            .expect("state change");
        assert_eq!(changed["workspacePath"], json!(folder.path));
    }

    fn counting_registry(name: &str) -> (Arc<Registry>, Arc<Mutex<usize>>) {
        let home = std::env::temp_dir().join(format!("pa-registry-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&home).expect("home");
        let sent = Arc::new(Mutex::new(0_usize));
        let seen = Arc::clone(&sent);
        let broadcast: Broadcast = Arc::new(move |message: &Value| {
            if message["type"] == "companyWorkspaces" {
                *seen.lock().expect("count") += 1;
            }
        });
        (Arc::new(Registry::new(home, broadcast)), sent)
    }

    #[tokio::test]
    async fn a_burst_of_recounts_publishes_once_after_250_ms() {
        let (registry, sent) = counting_registry("recount");
        for _ in 0..3 {
            Registry::schedule_recount(&registry);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            *sent.lock().expect("count"),
            0,
            "published inside the window"
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(*sent.lock().expect("count"), 1);
    }

    #[tokio::test]
    async fn the_presence_check_publishes_every_five_seconds() {
        let (registry, sent) = counting_registry("presence");
        Registry::watch_presence(&registry);
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert_eq!(*sent.lock().expect("count"), 0, "published before 5 s");
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!(*sent.lock().expect("count"), 1);
    }

    fn fresh_dirs(name: &str) -> (PathBuf, String) {
        let root = std::env::temp_dir().join(format!("pa-owner-reg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("work");
        std::fs::create_dir_all(&workspace).expect("workspace");
        (root.join("home"), workspace.to_string_lossy().into_owned())
    }

    /// TC-OWNER-02: a folder another live process owns is refused, never opened as a second writer.
    #[tokio::test]
    async fn a_folder_another_process_owns_is_refused() {
        let (home, workspace) = fresh_dirs("taken");
        let namespace = Folder::prepare(&home, &workspace)
            .expect("prepare")
            .namespace_dir();
        std::fs::create_dir_all(&namespace).expect("namespace");
        let descriptor = json!({ "pid": std::process::id(), "instanceNonce": "another-board" });
        std::fs::write(namespace.join("owner.json"), descriptor.to_string()).expect("descriptor");
        let registry = Registry::new(home, Arc::new(|_: &Value| {}));
        let refused = registry
            .open(&workspace)
            .await
            .expect_err("owned elsewhere");
        assert_eq!(refused.code, "workspace_open_failed");
        assert!(registry.open_folders().is_empty());
    }

    /// TC-BROKER-01 (Rust↔Rust, through a folder): the owner serves its snapshot to a follower
    /// holding the descriptor's nonce, after the privilege proof; its commands run on the folder.
    #[tokio::test]
    async fn an_owned_folder_serves_its_snapshot_over_the_broker() {
        let (home, workspace) = fresh_dirs("owned");
        let registry = Registry::new(home, Arc::new(|_: &Value| {}));
        let Ok(Opened::Owned(folder)) = registry.open(&workspace).await else {
            panic!("owned");
        };
        let namespace = PathBuf::from(folder.namespace_dir());
        let descriptor: Value = serde_json::from_slice(
            &std::fs::read(namespace.join("owner.json")).expect("descriptor"),
        )
        .expect("json");
        let nonce = descriptor["instanceNonce"].as_str().expect("nonce");
        let socket_dir = crate::company::broker::socket_dir().expect("dir");
        let endpoint = crate::company::broker::endpoint_for(&socket_dir, nonce).expect("endpoint");
        let wait = crate::company::broker::REQUEST_TIMEOUT;
        let proof = json!({ "privileged": true, "clientId": "follower-1" });
        let value = crate::company::broker::request(
            &endpoint,
            nonce,
            "company.snapshot",
            Some(proof),
            wait,
        )
        .await
        .expect("snapshot");
        assert_eq!(value["snapshot"], folder.snapshot());
        let unproven =
            crate::company::broker::request(&endpoint, nonce, "company.snapshot", None, wait)
                .await
                .expect_err("no proof");
        assert_eq!(unproven.code, "company_privileged_required");
        let rename = json!({ "privileged": true, "executionAllowed": true, "clientId": "c",
            "id": "0b9c7a52-5b35-4b52-9d1c-2f6a4c3a8e11", "name": "x" });
        let unknown = crate::company::broker::request(
            &endpoint,
            nonce,
            "company.session.rename",
            Some(rename),
            wait,
        )
        .await
        .expect_err("no such session");
        assert_eq!(unknown.code, "company_session_not_found");
    }

    /// TC-FOLLOW-07 (P2): a folder another live board owns is followed: it is listed open and
    /// active, the owner's frames reach this board tagged with it, and forgetting it leaves it.
    #[tokio::test]
    async fn a_folder_another_board_owns_is_followed_and_listed() {
        let (home, workspace) = fresh_dirs("followed");
        let owner = Registry::new(home.clone(), Arc::new(|_: &Value| {}));
        let Ok(Opened::Owned(folder)) = owner.open(&workspace).await else {
            panic!("owned");
        };
        let sent = Arc::new(Mutex::new(Vec::<Value>::new()));
        let seen = Arc::clone(&sent);
        let broadcast: Broadcast =
            Arc::new(move |m: &Value| seen.lock().expect("sent").push(m.clone()));
        let follower = Registry::new(home, broadcast);
        assert!(
            follower.open(&workspace).await.is_ok(),
            "followed, not refused"
        );
        let entries = follower.entries();
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0]["path"], json!(folder.path));
        assert_eq!(
            (entries[0]["open"].clone(), entries[0]["active"].clone()),
            (json!(true), json!(true))
        );
        assert_eq!(follower.active_path(), Some(folder.path.clone()));
        let pushed = |kind: &str| {
            sent.lock()
                .expect("sent")
                .iter()
                .filter(|m| m["type"] == kind)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pushed("companySnapshot")[0]["workspacePath"],
            json!(folder.path)
        );
        assert_ne!(pushed("companyWorkspaces").len(), 0);
        folder
            .coordinator
            .emit(&json!({ "type": "companyStateChanged", "revision": 42 }));
        for _ in 0..80 {
            if pushed("companyStateChanged")
                .iter()
                .any(|m| m["revision"] == 42)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let changed = pushed("companyStateChanged");
        let changed = changed
            .iter()
            .find(|m| m["revision"] == 42)
            .expect("drained");
        assert_eq!(changed["workspacePath"], json!(folder.path));
        // Forget takes the path as listed (workspaceRegistry.ts forget), never resolved on disk: the
        // listed one is canonical, the temp spelling may not be (/var -> /private/var on macOS).
        follower.forget(&folder.path).await.expect("forget");
        assert!(follower.entries().iter().all(|e| e["open"] == false));
        assert_eq!(follower.active_path(), None);
    }

    #[tokio::test]
    async fn a_missing_folder_is_refused_with_nodes_message() {
        let registry = Registry::new(std::env::temp_dir(), Arc::new(|_: &Value| {}));
        let missing = std::env::temp_dir().join("pa-registry-no-such-folder-x1");
        let error = registry
            .open(&missing.to_string_lossy())
            .await
            .expect_err("missing");
        assert_eq!(error.code, "workspace_invalid");
        assert_eq!(
            error.message.as_deref(),
            Some(format!("Không tìm thấy thư mục: {}", missing.display()).as_str())
        );
    }
}
