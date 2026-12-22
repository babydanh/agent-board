//! Company store: the durable files of one folder's company namespace, ported from
//! `server/src/company/companyStore.ts` (task 3.9, port-only, design §12b.2 P).
//!
//! Layout under `<home>/.pixel-agents/company/<sha256(workspace key)>/`, the same bytes Node
//! reads and writes (TC-COMPANY-FILES-01):
//!
//! - `events.jsonl`: append-only journal of committed events, one compact JSON per line (authority)
//! - `state.json`: snapshot as of the last commit, pretty JSON (cache)
//! - `artifacts/<uuid>.bin` + `<uuid>.meta.json` (`{contentType, byteLength}`)
//!
//! Durability rules as in Node: an artifact is synced before it is returned; the journal line
//! is appended and synced before the snapshot; a torn final line is kept as a recovery
//! artifact and the journal is truncated to its last newline; a malformed complete line fails
//! closed (`company_store_corrupt`) and is never reset.
//!
//! Scope: per folder (one namespace directory). The home directory is a parameter, never read
//! from the environment. Commits and loads of one namespace are serialized by `&mut self` and,
//! across store values in one process, by a process-wide lock per namespace directory; the
//! cross-process single writer is the ownership lock (not this module). The snapshot temp file
//! is Rust's own (`state.json.rust.tmp`), never Node's `state.json.tmp`. Node writes these
//! files with default permissions, so Rust sets no mode either.
//!
//! Decisions: IO failures Node raises as raw `fs` errors are `company_store_io` here; an
//! unparsable snapshot (including one whose entities break the schema) replays the journal
//! from the initial state, as Node does for an unreadable one. Artifact ids come from the
//! caller's [`IdSource`] (`pa-domain` draws no OS randomness) and must be UUIDs. A journal line
//! that is not JSON, or whose envelope has no integer `sequence` / `baseRevision` or no
//! `changes` array, is `company_store_corrupt` (Node fails such a line too); a change that is
//! valid JSON but does not fit the wire types (an unknown field or entity: Node replays it with
//! a bare `JSON.parse`) is skipped and listed in [`CompanyStore::journal_skips`] for the host
//! to warn about, so the namespace stays open; while any is listed, commits append to the
//! journal but leave `state.json` alone, so after a rollback Node rebuilds from its own
//! snapshot plus the journal and loses nothing. Files are written as `JSON.stringify` writes
//! them (integral doubles without `.0`); object key order still differs (see
//! [`crate::company::state`]).
//!
//! Node cases ported (`server/__tests__/companyStore.test.ts`): "replays committed events
//! after reopening the same workspace store", "atomically replaces the persisted snapshot after
//! each committed event", "pages artifacts by raw-byte offset without losing UTF-8 bytes",
//! "retains an incomplete final journal record as a readable recovery artifact", "refuses a
//! malformed complete journal record without resetting committed state", "rejects nonexistent
//! and non-directory workspace roots".

mod fs;
mod json;
#[cfg(test)]
pub(crate) mod std_fs;
#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use pa_protocol::messages::{ArtifactPage, CompanyChange};
use serde::Deserialize;

pub use fs::FileStore;

use crate::company::engine::IdSource;
use crate::company::state::{
    CompanyError, CompanyEvent, CompanyModelResolution, CompanyState, apply_company_event,
    create_initial_company_state, with_missing_role_profiles,
};

/// Directory under the home that holds the board's files (`LAYOUT_FILE_DIR`).
pub const LAYOUT_FILE_DIR: &str = ".pixel-agents";
/// `COMPANY_STATE_DIR`.
pub const COMPANY_STATE_DIR: &str = "company";
/// `COMPANY_STATE_FILE`.
pub const COMPANY_STATE_FILE: &str = "state.json";
/// `COMPANY_JOURNAL_FILE`.
pub const COMPANY_JOURNAL_FILE: &str = "events.jsonl";
/// `COMPANY_ARTIFACT_DIR`.
pub const COMPANY_ARTIFACT_DIR: &str = "artifacts";
/// `COMPANY_ARTIFACT_BODY_SUFFIX`.
pub const COMPANY_ARTIFACT_BODY_SUFFIX: &str = ".bin";
/// `COMPANY_ARTIFACT_META_SUFFIX`.
pub const COMPANY_ARTIFACT_META_SUFFIX: &str = ".meta.json";
/// `COMPANY_ARTIFACT_PAGE_BYTES`.
pub const COMPANY_ARTIFACT_PAGE_BYTES: usize = 64 * 1024;
/// The page size as the f64 Node computes with (64 KiB is exact in f64).
const PAGE_BYTES_F64: f64 = 65_536.0;
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";
const SNAPSHOT_TMP_FILE: &str = "state.json.rust.tmp";

/// A workspace's real path and its namespace identity key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalWorkspace {
    /// Real path, as settings report it.
    pub real_path: String,
    /// Folded identity key: lower-cased on Windows (`toPathKey`) and on macOS.
    pub key: String,
}

fn io_error(context: &str, err: &std::io::Error) -> CompanyError {
    CompanyError::new("company_store_io", format!("{context}: {err}"))
}

/// `canonicalizeWorkspace`.
///
/// # Errors
/// `invalid_workspace` for an empty path, a path that does not exist or is not a directory.
pub fn canonicalize_workspace(
    fs: &impl FileStore,
    workspace_path: &str,
) -> Result<CanonicalWorkspace, CompanyError> {
    if workspace_path.trim().is_empty() {
        return Err(CompanyError::new(
            "invalid_workspace",
            "Workspace path is empty.",
        ));
    }
    let real = fs.canonicalize(Path::new(workspace_path)).map_err(|_| {
        CompanyError::new(
            "invalid_workspace",
            format!("Workspace does not exist: {workspace_path}"),
        )
    })?;
    if !fs.is_dir(&real) {
        return Err(CompanyError::new(
            "invalid_workspace",
            format!("Workspace is not a directory: {workspace_path}"),
        ));
    }
    let real_path = real.to_string_lossy().into_owned();
    let key = if cfg!(any(windows, target_os = "macos")) {
        real_path.to_lowercase()
    } else {
        real_path.clone()
    };
    Ok(CanonicalWorkspace { real_path, key })
}

/// Lower-case hex SHA-256 of a string's UTF-8 bytes.
#[must_use]
pub fn sha256_hex(text: &str) -> String {
    use sha2::Digest as _;
    use std::fmt::Write as _;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// `companyNamespaceDir`, with the home directory as a parameter.
#[must_use]
pub fn company_namespace_dir(home: &Path, workspace_key: &str) -> PathBuf {
    home.join(LAYOUT_FILE_DIR)
        .join(COMPANY_STATE_DIR)
        .join(sha256_hex(workspace_key))
}

/// `COMPANY_ARTIFACT_ID_PATTERN`: a UUID of version 1-8 and variant 8-b, any case.
#[must_use]
pub fn is_artifact_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    let hex_at = |i: usize| bytes[i].is_ascii_hexdigit();
    let dashes = [8, 13, 18, 23];
    (0..36).all(|i| {
        if dashes.contains(&i) {
            bytes[i] == b'-'
        } else {
            hex_at(i)
        }
    }) && (b'1'..=b'8').contains(&bytes[14])
        && matches!(bytes[19].to_ascii_lowercase(), b'8' | b'9' | b'a' | b'b')
}

/// One lock per namespace directory for the whole process, so two store values on the same
/// folder never interleave a journal append with a snapshot write.
fn namespace_lock(dir: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut map = LOCKS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(map.entry(dir.to_path_buf()).or_default())
}

/// A journal change the Rust wire types cannot read, skipped on load (Node replays it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalSkip {
    /// Sequence of the event that carries it.
    pub sequence: i64,
    /// Index of the change in that event.
    pub change_index: usize,
    /// Why it does not parse.
    pub reason: String,
}

/// One journal record as JSON: the envelope typed, the changes left raw until they are
/// applied, so a change the wire types cannot read is skipped instead of failing the load.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JournalRecord {
    #[serde(default)]
    id: String,
    sequence: i64,
    #[serde(default)]
    at: String,
    base_revision: i64,
    changes: Vec<serde_json::Value>,
}

impl JournalRecord {
    /// The typed event; changes that do not parse are left out and pushed to `skips`.
    fn into_event(self, skips: &mut Vec<JournalSkip>) -> CompanyEvent {
        let mut changes = Vec::with_capacity(self.changes.len());
        for (change_index, raw) in self.changes.into_iter().enumerate() {
            match serde_json::from_value::<CompanyChange>(raw) {
                Ok(change) => changes.push(change),
                Err(err) => skips.push(JournalSkip {
                    sequence: self.sequence,
                    change_index,
                    reason: err.to_string(),
                }),
            }
        }
        CompanyEvent {
            id: self.id,
            sequence: self.sequence,
            at: self.at,
            base_revision: self.base_revision,
            changes,
        }
    }
}

/// Complete records of the journal plus the bytes of an interrupted final record.
struct JournalRead {
    events: Vec<JournalRecord>,
    torn_tail: Option<Vec<u8>>,
}

/// The durable store of one folder's company namespace.
#[derive(Debug)]
pub struct CompanyStore<F: FileStore, I: IdSource> {
    fs: F,
    ids: I,
    workspace_key: String,
    workspace_path: String,
    namespace_dir: PathBuf,
    state: CompanyState,
    model_roles: Option<CompanyModelResolution>,
    recovery_artifact_ids: Vec<String>,
    journal_skips: Vec<JournalSkip>,
}

impl<F: FileStore, I: IdSource> CompanyStore<F, I> {
    /// `CompanyStore.open`: canonicalizes the workspace and creates the namespace (with its
    /// artifact directory) under `home` without reading it. Artifact ids come from `ids` (Node's
    /// `randomUUID()`; the host passes a UUID v4 source).
    ///
    /// # Errors
    /// `invalid_workspace`, `company_store_io`.
    pub fn open(
        fs: F,
        ids: I,
        home: &Path,
        workspace_path: &str,
        model_roles: Option<CompanyModelResolution>,
    ) -> Result<Self, CompanyError> {
        let canonical = canonicalize_workspace(&fs, workspace_path)?;
        let namespace_dir = company_namespace_dir(home, &canonical.key);
        Self::open_dir(fs, ids, namespace_dir, canonical, model_roles)
    }

    /// Opens a namespace at an explicit directory (the caller already resolved it).
    ///
    /// # Errors
    /// `company_store_io` when the directory cannot be created.
    pub fn open_dir(
        fs: F,
        ids: I,
        namespace_dir: PathBuf,
        workspace: CanonicalWorkspace,
        model_roles: Option<CompanyModelResolution>,
    ) -> Result<Self, CompanyError> {
        fs.create_dir_all(&namespace_dir.join(COMPANY_ARTIFACT_DIR))
            .map_err(|e| io_error("create namespace", &e))?;
        let state = create_initial_company_state(&workspace.real_path, model_roles.as_ref());
        Ok(Self {
            fs,
            ids,
            workspace_key: workspace.key,
            workspace_path: workspace.real_path,
            namespace_dir,
            state,
            model_roles,
            recovery_artifact_ids: Vec::new(),
            journal_skips: Vec::new(),
        })
    }

    /// Folded identity key.
    #[must_use]
    pub fn workspace_key(&self) -> &str {
        &self.workspace_key
    }
    /// Canonical real path.
    #[must_use]
    pub fn workspace_path(&self) -> &str {
        &self.workspace_path
    }
    /// Namespace directory.
    #[must_use]
    pub fn namespace_dir(&self) -> &Path {
        &self.namespace_dir
    }
    /// Ids of recovery artifacts written by the last `load`.
    #[must_use]
    pub fn recovery_artifact_ids(&self) -> &[String] {
        &self.recovery_artifact_ids
    }
    /// Journal changes the last `load` skipped because they do not fit the wire types; the
    /// host logs them. While any exists, commits leave `state.json` alone.
    #[must_use]
    pub fn journal_skips(&self) -> &[JournalSkip] {
        &self.journal_skips
    }
    /// Last loaded or committed state.
    #[must_use]
    pub fn state(&self) -> &CompanyState {
        &self.state
    }

    /// `load`: snapshot plus the journal events after it; a torn tail becomes a recovery
    /// artifact and is cut off; missing role profiles are added. Idempotent.
    ///
    /// # Errors
    /// `company_store_corrupt` for a malformed complete record, `company_revision_conflict` /
    /// `company_sequence_conflict` for a journal that does not follow the snapshot,
    /// `company_store_io`.
    pub fn load(&mut self) -> Result<&CompanyState, CompanyError> {
        let lock = namespace_lock(&self.namespace_dir);
        let _guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.recovery_artifact_ids.clear();
        self.journal_skips.clear();
        let mut state = self.read_snapshot();
        let journal = self.read_journal()?;
        if let Some(tail) = journal.torn_tail {
            // Keep the interrupted bytes before truncating, so a copy survives a failed truncate.
            let id = self.write_artifact(&tail, DEFAULT_CONTENT_TYPE)?;
            self.recovery_artifact_ids.push(id);
            self.truncate_journal_to_last_complete_line()?;
        }
        for record in journal.events {
            if record.sequence <= state.revision {
                continue;
            }
            let event = record.into_event(&mut self.journal_skips);
            state = apply_company_event(&state, &event)?;
        }
        self.state = with_missing_role_profiles(state, self.model_roles.as_ref());
        Ok(&self.state)
    }

    /// `commit`: the synced journal append is the commit point; the snapshot follows.
    ///
    /// # Errors
    /// `company_revision_conflict`, `company_sequence_conflict`, `company_store_io`.
    pub fn commit(&mut self, event: &CompanyEvent) -> Result<(), CompanyError> {
        let lock = namespace_lock(&self.namespace_dir);
        let _guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if event.base_revision != self.state.revision {
            return Err(CompanyError::new(
                "company_revision_conflict",
                format!(
                    "Cannot commit at base {}; store is at {}.",
                    event.base_revision, self.state.revision
                ),
            ));
        }
        let next = apply_company_event(&self.state, event)?;
        self.fs
            .create_dir_all(&self.namespace_dir)
            .map_err(|e| io_error("create namespace", &e))?;
        let mut line = json::to_vec(event)
            .map_err(|e| CompanyError::new("company_store_io", format!("encode event: {e}")))?;
        line.push(b'\n');
        self.fs
            .append_synced(&self.namespace_dir.join(COMPANY_JOURNAL_FILE), &line)
            .map_err(|e| io_error("append journal", &e))?;
        self.state = next;
        if !self.journal_skips.is_empty() {
            // The state lacks the skipped changes; Node's snapshot plus its journal replay stay
            // the authority, so a rollback to Node loses nothing.
            return Ok(());
        }
        self.write_snapshot()
    }

    /// `writeArtifact`: body then metadata, each synced; returns the id the id source gave.
    ///
    /// # Errors
    /// `invalid_artifact_id` when the id source gives anything but a UUID (it names the files),
    /// `company_store_io`.
    pub fn write_artifact(
        &mut self,
        content: &[u8],
        content_type: &str,
    ) -> Result<String, CompanyError> {
        let id = self.ids.next_id();
        if !is_artifact_id(&id) {
            return Err(CompanyError::new(
                "invalid_artifact_id",
                format!("Id source gave a non-UUID artifact id: {id}"),
            ));
        }
        let dir = self.namespace_dir.join(COMPANY_ARTIFACT_DIR);
        self.fs
            .create_dir_all(&dir)
            .map_err(|e| io_error("create artifacts", &e))?;
        self.fs
            .write_new_synced(
                &dir.join(format!("{id}{COMPANY_ARTIFACT_BODY_SUFFIX}")),
                content,
            )
            .map_err(|e| io_error("write artifact", &e))?;
        let meta = serde_json::json!({"contentType": content_type, "byteLength": content.len()});
        self.fs
            .write_new_synced(
                &dir.join(format!("{id}{COMPANY_ARTIFACT_META_SUFFIX}")),
                meta.to_string().as_bytes(),
            )
            .map_err(|e| io_error("write artifact meta", &e))?;
        Ok(id)
    }

    /// `readArtifact`: up to one page of raw bytes from `offset`. `offset` and `limit` follow
    /// Node's number rules (non-finite or negative offset is 0; `floor(limit) || page`, at
    /// least 1, at most one page).
    ///
    /// # Errors
    /// `invalid_artifact_id`, `artifact_not_found`, `company_store_io`.
    pub fn read_artifact(
        &self,
        id: &str,
        offset: f64,
        limit: f64,
    ) -> Result<ArtifactPage, CompanyError> {
        if !is_artifact_id(id) {
            return Err(CompanyError::new(
                "invalid_artifact_id",
                format!("Not an artifact id: {id}"),
            ));
        }
        let dir = self.namespace_dir.join(COMPANY_ARTIFACT_DIR);
        let body = dir.join(format!("{id}{COMPANY_ARTIFACT_BODY_SUFFIX}"));
        let (content_type, total_bytes) = read_meta(
            &self.fs,
            &dir.join(format!("{id}{COMPANY_ARTIFACT_META_SUFFIX}")),
        )
        .map_or_else(
            || {
                self.fs
                    .len(&body)
                    .map(|m| {
                        (
                            DEFAULT_CONTENT_TYPE.to_owned(),
                            i64::try_from(m).unwrap_or(i64::MAX),
                        )
                    })
                    .map_err(|_| {
                        CompanyError::new("artifact_not_found", format!("Unknown artifact: {id}"))
                    })
            },
            Ok,
        )?;
        let safe_offset = if offset.is_finite() && offset > 0.0 {
            offset.floor()
        } else {
            0.0
        };
        let floored = limit.floor();
        let wanted = if floored.is_nan() || floored == 0.0 {
            PAGE_BYTES_F64
        } else {
            floored
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 1..=page"
        )]
        let page_size = wanted.clamp(1.0, PAGE_BYTES_F64) as usize;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "finite, non-negative"
        )]
        let start = safe_offset as u64;
        let buffer = self
            .fs
            .read_range(&body, start, page_size)
            .map_err(|e| io_error("read artifact", &e))?;
        let offset = i64::try_from(start).unwrap_or(i64::MAX);
        let read = i64::try_from(buffer.len()).unwrap_or(i64::MAX);
        Ok(ArtifactPage {
            id: id.to_owned(),
            offset,
            total_bytes,
            data_base64: BASE64.encode(&buffer),
            content_type,
            eof: offset.saturating_add(read) >= total_bytes,
        })
    }

    /// `hasArtifact`: the body is on disk.
    #[must_use]
    pub fn has_artifact(&self, id: &str) -> bool {
        let body = self
            .namespace_dir
            .join(COMPANY_ARTIFACT_DIR)
            .join(format!("{id}{COMPANY_ARTIFACT_BODY_SUFFIX}"));
        is_artifact_id(id) && self.fs.is_file(&body)
    }

    fn read_snapshot(&self) -> CompanyState {
        let Ok(raw) = self.fs.read(&self.namespace_dir.join(COMPANY_STATE_FILE)) else {
            return create_initial_company_state(&self.workspace_path, self.model_roles.as_ref());
        };
        // The snapshot is a cache; an unreadable one replays the journal (Node uses the fallback models here).
        serde_json::from_slice(&raw)
            .unwrap_or_else(|_| create_initial_company_state(&self.workspace_path, None))
    }

    fn read_journal(&self) -> Result<JournalRead, CompanyError> {
        let Ok(raw) = self.fs.read(&self.namespace_dir.join(COMPANY_JOURNAL_FILE)) else {
            return Ok(JournalRead {
                events: Vec::new(),
                torn_tail: None,
            });
        };
        let complete_len = raw.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let (complete, tail) = raw.split_at(complete_len);
        let mut events = Vec::new();
        for line in String::from_utf8_lossy(complete).split('\n') {
            if line.trim().is_empty() {
                continue;
            }
            let event = serde_json::from_str(line).map_err(|e| {
                CompanyError::new(
                    "company_store_corrupt",
                    format!("Journal contains a malformed record: {e}"),
                )
            })?;
            events.push(event);
        }
        let torn_tail = (!tail.is_empty()).then(|| tail.to_vec());
        Ok(JournalRead { events, torn_tail })
    }

    fn truncate_journal_to_last_complete_line(&self) -> Result<(), CompanyError> {
        let path = self.namespace_dir.join(COMPANY_JOURNAL_FILE);
        let raw = self
            .fs
            .read(&path)
            .map_err(|e| io_error("read journal", &e))?;
        let keep = raw.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.fs
            .truncate_synced(&path, keep as u64)
            .map_err(|e| io_error("truncate journal", &e))
    }

    fn write_snapshot(&self) -> Result<(), CompanyError> {
        let tmp = self.namespace_dir.join(SNAPSHOT_TMP_FILE);
        let body = json::to_vec_pretty(&self.state)
            .map_err(|e| CompanyError::new("company_store_io", format!("encode snapshot: {e}")))?;
        self.fs
            .write_synced(&tmp, &body)
            .map_err(|e| io_error("write snapshot", &e))?;
        self.fs
            .rename(&tmp, &self.namespace_dir.join(COMPANY_STATE_FILE))
            .map_err(|e| io_error("replace snapshot", &e))
    }
}

/// `{contentType, byteLength}` with Node's defaults for a wrong type; `None` when the file is
/// missing or not JSON.
fn read_meta(fs: &impl FileStore, path: &Path) -> Option<(String, i64)> {
    let meta: serde_json::Value = serde_json::from_slice(&fs.read(path).ok()?).ok()?;
    let content_type = meta
        .get("contentType")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(DEFAULT_CONTENT_TYPE)
        .to_owned();
    #[expect(clippy::cast_possible_truncation, reason = "byte lengths are integers")]
    let total = meta
        .get("byteLength")
        .and_then(serde_json::Value::as_f64)
        .map_or(0, |n| n as i64);
    Some((content_type, total))
}
