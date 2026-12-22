//! Shared seams of the P3 slices (design §12b.6): the handles a slice module
//! hands to the slices that require it, the hooks the host runs when a Node
//! generation ends, the per-folder `rust-instance.lock`, `slices.folderState`
//! and the reverse-replica helpers.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs};
use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// RPC prefix of the shared slice service (`slices.folderState`).
pub const NAME: &str = "slices";

/// How long a folder's close may take before Node stops waiting for its
/// answer (it then keeps the folder until the late answer). Sent to Node as
/// `closeWaitMs` in the hello reply; `pa-cli`'s shutdown grace derives from it.
/// Starting value, not measured yet (§12b.6).
pub const CLOSE_WAIT: Duration = Duration::from_secs(15);

/// Longest the host waits for every generation-closed hook before it spawns
/// the next Node child or exits anyway. Starting value.
pub const GENERATION_CLOSE: Duration = Duration::from_secs(30);

/// The per-folder lock file Rust keeps while a slice instance of that folder lives.
pub const LOCK_FILE: &str = "rust-instance.lock";

/// Age after which an unparsable lock file counts as a torn write and is
/// reclaimed; younger, a writer may still be mid-write. Node's
/// `COMPANY_LOCK_TORN_DESCRIPTOR_MS` (`server/src/company/constants.ts`).
const TORN_LOCK_FILE: Duration = Duration::from_secs(5);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A hook run once when a Node generation ends.
pub type GenerationHook = Box<dyn Fn(u64) -> BoxFuture<()> + Send + Sync>;

/// What slice modules share while they register: the handles of the slices
/// they require and the hooks of a generation close.
pub struct SliceHandles {
    handles: HashMap<String, Arc<dyn Any + Send + Sync>>,
    hooks: Vec<(&'static str, GenerationHook)>,
    /// The module registering now; names its hooks in the host's log.
    current: &'static str,
}

impl std::fmt::Debug for SliceHandles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SliceHandles")
            .field("handles", &self.handles.keys().collect::<Vec<_>>())
            .field("hooks", &self.hooks.len())
            .field("current", &self.current)
            .finish()
    }
}

impl Default for SliceHandles {
    fn default() -> Self {
        Self {
            handles: HashMap::new(),
            hooks: Vec::new(),
            current: NAME,
        }
    }
}

impl SliceHandles {
    /// Publishes `handle` under the slice `name` for the slices that require it.
    pub fn insert<T: Send + Sync + 'static>(&mut self, name: &str, handle: Arc<T>) {
        self.handles.insert(name.to_owned(), handle);
    }

    /// The handle a required slice published, if it is listed and of type `T`.
    #[must_use]
    pub fn get<T: Send + Sync + 'static>(&self, name: &str) -> Option<Arc<T>> {
        Arc::clone(self.handles.get(name)?).downcast::<T>().ok()
    }

    /// Runs `hook` with the generation when the host sees that Node child end.
    pub fn on_generation_closed(&mut self, hook: GenerationHook) {
        self.hooks.push((self.current, hook));
    }

    /// Names the hooks added from now on after `module` (the registering slice).
    pub fn registering(&mut self, module: &'static str) {
        self.current = module;
    }

    /// The hooks added so far, ready for the host.
    #[must_use]
    pub fn into_hooks(self) -> SliceHooks {
        SliceHooks {
            hooks: Arc::new(self.hooks),
            closed: Mutex::default(),
            running: Arc::default(),
        }
    }
}

/// The generation-closed hooks of every registered slice.
pub struct SliceHooks {
    hooks: Arc<Vec<(&'static str, GenerationHook)>>,
    closed: Mutex<HashSet<u64>>,
    running: Arc<Mutex<Vec<&'static str>>>,
}

impl std::fmt::Debug for SliceHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SliceHooks")
            .field("hooks", &self.hooks.len())
            .finish_non_exhaustive()
    }
}

impl SliceHooks {
    /// No hooks (nothing listed).
    #[must_use]
    pub fn none() -> Self {
        SliceHandles::default().into_hooks()
    }

    /// Runs every hook for `generation`, concurrently, once per generation (a
    /// second call for the same generation resolves at once). Each hook runs
    /// in its own task, so a caller that stops waiting does not cut it. Their
    /// synchronous parts run in reverse registration order: slices register in
    /// dependency order, so a slice closes before the slices it requires, as
    /// Node's host disposes the squad before its work items.
    pub fn close_generation(&self, generation: u64) -> BoxFuture<()> {
        if !lock(&self.closed).insert(generation) {
            return Box::pin(async {});
        }
        let tasks: Vec<_> = self
            .hooks
            .iter()
            .rev()
            .map(|(name, hook)| {
                let name: &'static str = name;
                let work = hook(generation);
                let running = Arc::clone(&self.running);
                lock(&running).push(name);
                tokio::spawn(async move {
                    work.await;
                    let mut names = lock(&running);
                    if let Some(at) = names.iter().position(|n| *n == name) {
                        names.remove(at);
                    }
                })
            })
            .collect();
        Box::pin(async move {
            for task in tasks {
                // A panicking hook has ended too; the others still count.
                let _ = task.await;
            }
        })
    }

    /// Modules whose hooks are still running, for the host's log line.
    #[must_use]
    pub fn running(&self) -> Vec<&'static str> {
        lock(&self.running).clone()
    }
}

/// Per-host identity written into every lock file (the owner descriptor's format).
struct HostIdentity {
    pid: u32,
    start_time_ms: u64,
    nonce: String,
}

fn host_identity() -> &'static HostIdentity {
    static IDENTITY: OnceLock<HostIdentity> = OnceLock::new();
    IDENTITY.get_or_init(|| {
        let pid = std::process::id();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        let start_time_ms = match NativeOs.probe(pid) {
            ProbeResult::Running(identity) => identity.start_time_ms.unwrap_or(now),
            _ => now,
        };
        // A per-launch random value from the OS; Secret is the crate's source of one.
        let nonce = pa_rpc::Secret::generate().map_or_else(
            |_| format!("{pid}-{now}"),
            |secret| secret.expose().to_owned(),
        );
        HostIdentity {
            pid,
            start_time_ms,
            nonce,
        }
    })
}

/// Whether `pid` runs; an unreadable answer counts as alive (fail-closed).
fn pid_alive(pid: u64) -> bool {
    let Ok(pid) = u32::try_from(pid) else {
        return false;
    };
    !matches!(NativeOs.probe(pid), ProbeResult::Absent)
}

/// Shares of one folder's lock: how many, and how many of them are closing.
#[derive(Default)]
struct Shares {
    count: usize,
    closing: usize,
}

fn shares() -> MutexGuard<'static, HashMap<PathBuf, Shares>> {
    static SHARES: OnceLock<Mutex<HashMap<PathBuf, Shares>>> = OnceLock::new();
    lock(SHARES.get_or_init(Mutex::default))
}

/// The per-folder `rust-instance.lock`: one file per folder, shared by that
/// folder's slice instances (work items, squad), created exclusively with
/// the first share and removed when the last share drops.
#[derive(Debug)]
pub struct FolderLock;

impl FolderLock {
    /// Takes a share of `namespace_dir`'s lock, creating the file with the
    /// first share. A file naming a dead pid, this host's own stale file, or
    /// an unparsable file older than the torn-write window is reclaimed.
    ///
    /// # Errors
    /// `AlreadyExists` while another live process holds the file, or the
    /// file cannot be written.
    pub fn share(namespace_dir: &Path) -> io::Result<FolderLockShare> {
        let dir = namespace_dir.to_path_buf();
        let mut all = shares();
        let entry = all.entry(dir.clone()).or_default();
        if entry.count == 0 {
            create_lock_file(&dir)?;
        }
        entry.count += 1;
        Ok(FolderLockShare {
            dir,
            closing: Mutex::new(false),
        })
    }
}

/// One share of a folder's lock; gives the share back on drop (also when
/// the task holding it panics).
#[derive(Debug)]
pub struct FolderLockShare {
    dir: PathBuf,
    closing: Mutex<bool>,
}

impl FolderLockShare {
    /// Marks this share's instance as closing (`slices.folderState` then says
    /// `closing` once every share of the folder is closing).
    pub fn closing(&self) {
        let mut closing = lock(&self.closing);
        if !*closing {
            *closing = true;
            if let Some(entry) = shares().get_mut(&self.dir) {
                entry.closing += 1;
            }
        }
    }
}

impl Drop for FolderLockShare {
    fn drop(&mut self) {
        let was_closing = *lock(&self.closing);
        let mut all = shares();
        let Some(entry) = all.get_mut(&self.dir) else {
            return;
        };
        entry.count -= 1;
        entry.closing -= usize::from(was_closing);
        if entry.count == 0 {
            all.remove(&self.dir);
            remove_own_lock_file(&self.dir);
        }
    }
}

/// The lock file's identity fields, when it parses.
fn read_lock_file(path: &Path) -> Option<(u64, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let pid = value["pid"].as_u64()?;
    let nonce = value["instanceNonce"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    Some((pid, nonce))
}

fn create_lock_file(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(LOCK_FILE);
    let me = host_identity();
    for _ in 0..2 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                let body = json!({
                    "pid": me.pid,
                    "processStartTime": me.start_time_ms,
                    "instanceNonce": me.nonce,
                });
                file.write_all(body.to_string().as_bytes())?;
                return file.sync_all();
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let stale = match read_lock_file(&path) {
                    Some((pid, nonce)) => !pid_alive(pid) || nonce == me.nonce,
                    None => is_torn(&path),
                };
                if !stale {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("{} is held by a live process", path.display()),
                    ));
                }
                std::fs::remove_file(&path)?;
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{} could not be reclaimed", path.display()),
    ))
}

/// Whether an unparsable lock file is older than `TORN_LOCK_FILE`.
fn is_torn(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age > TORN_LOCK_FILE)
}

/// Removes the folder's lock file only when it is this host's own.
fn remove_own_lock_file(dir: &Path) {
    let path = dir.join(LOCK_FILE);
    if read_lock_file(&path).is_some_and(|(_, nonce)| nonce == host_identity().nonce) {
        // A failed removal (a scanner holding the file) is reclaimed later.
        let _ = std::fs::remove_file(&path);
    }
}

/// `live`, `closing` or `none` for one folder. On `none` a stale lock file
/// of this host (a removal that failed) is removed first.
#[must_use]
pub fn folder_state(namespace_dir: &Path) -> &'static str {
    // Held through the removal, as in `share` and `Drop`: a share taken in
    // between would otherwise lose the file it just created.
    let all = shares();
    let state = all
        .get(namespace_dir)
        .map(|entry| (entry.count, entry.closing));
    match state {
        Some((count, closing)) if count > closing => "live",
        Some((count, _)) if count > 0 => "closing",
        _ => {
            remove_own_lock_file(namespace_dir);
            "none"
        }
    }
}

/// `slices.folderState {namespaceDir}`.
struct Slices;

impl Service for Slices {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let answer = match (method, params["namespaceDir"].as_str()) {
            ("folderState", Some(dir)) => Ok(json!(folder_state(Path::new(dir)))),
            ("folderState", None) => Err(RpcError::InvalidParams(
                "folderState takes {namespaceDir}".to_owned(),
            )),
            (other, _) => Err(RpcError::MethodNotFound(format!("{NAME}.{other}"))),
        };
        Box::pin(async move { answer })
    }
}

/// Adds the shared `slices` service.
pub(crate) fn register(registry: Registry) -> Registry {
    registry.with(NAME, Arc::new(Slices))
}

/// The last reverse replica Rust applied for one instance, by
/// `(generation, version)`; older or equal pairs are ignored.
#[derive(Debug)]
pub struct ReplicaCell<T> {
    latest: Mutex<Option<Versioned<T>>>,
}

/// A replica value with the `(generation, version)` it came with.
type Versioned<T> = ((u64, u64), Arc<T>);

impl<T> Default for ReplicaCell<T> {
    fn default() -> Self {
        Self {
            latest: Mutex::new(None),
        }
    }
}

impl<T> ReplicaCell<T> {
    /// Keeps `value` when `(generation, version)` is newer than the kept one; true then.
    pub fn apply(&self, generation: u64, version: u64, value: T) -> bool {
        let mut latest = lock(&self.latest);
        if latest
            .as_ref()
            .is_some_and(|(seen, _)| *seen >= (generation, version))
        {
            return false;
        }
        *latest = Some(((generation, version), Arc::new(value)));
        true
    }

    /// The kept value.
    #[must_use]
    pub fn get(&self) -> Option<Arc<T>> {
        lock(&self.latest)
            .as_ref()
            .map(|(_, value)| Arc::clone(value))
    }
}

/// Reverse call whose Node handler answers `{result, replica?}`: applies
/// `replica` to `cell` (with the peer's generation) before returning `result`.
///
/// # Errors
/// The call's own error, or `Protocol` when the answer is not that shape.
pub async fn call_node_with_replica<T: DeserializeOwned>(
    hub: &Hub,
    method: &str,
    params: Value,
    timeout: Duration,
    cell: &ReplicaCell<T>,
) -> Result<Value, RpcError> {
    let mut answer = hub.call(method, params, timeout).await?;
    let Some(object) = answer.as_object_mut() else {
        return Err(RpcError::Protocol(format!(
            "{method} answered without {{result}}"
        )));
    };
    let result = object.remove("result").unwrap_or(Value::Null);
    if let Some(replica) = object.remove("replica").filter(|r| !r.is_null()) {
        let version = replica["version"]
            .as_u64()
            .ok_or_else(|| RpcError::Protocol(format!("{method} replica has no version")))?;
        let value = serde_json::from_value(replica)
            .map_err(|error| RpcError::Protocol(format!("{method} replica: {error}")))?;
        cell.apply(hub.generation().unwrap_or(0), version, value);
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
