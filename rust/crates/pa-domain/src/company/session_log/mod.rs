//! Durable, per-session activity log for the company board, ported from
//! `server/src/company/sessionLog.ts` (task 3.9, port-only, design §12b.2 P). Each company session
//! appends to its own `<sessionId>.jsonl` under the workspace namespace, so the log survives a board
//! reload and a server restart. Every entry is pushed to the host once it is on disk, and replayed
//! from disk on request. Assistant text is coalesced into paragraph-sized entries; every other
//! event is one entry; held text is flushed before a non-text entry so the log keeps the order
//! things happened in.
//!
//! Scope: per folder. One [`SessionLog`] owns one directory (`<namespace>/logs`, see
//! [`session_log_directory`]) and the append state (next `seq`, size, torn tail) of the files it has
//! touched; the read functions are stateless. Nothing is per Node generation or per socket.
//!
//! Decisions (differences from Node):
//! - Writes are synchronous through [`FileStore`], so Node's module-level per-file promise chain
//!   (which only serialized async writes, and let a reader in the same process see queued appends)
//!   has no counterpart: every entry is on disk when `record` / `text` / `flush` returns, and one host
//!   owns one directory (two writers on a directory would interleave, as two Node processes would).
//!   `drain` is `flush_all`.
//! - A failed append is reported through [`SessionLogOptions::on_write_error`] where Node calls
//!   `console.error`; the failed entry is lost, its `seq` is not consumed, the next append starts a fresh
//!   line. The unsafe-id error is still returned to the caller, as Node throws it synchronously.
//! - Lines are written in schema key order (`seq, at, kind, runEpoch, taskId, text, toolName,
//!   exitCode, ok`); Node writes the caller's key order. Readers are order-insensitive.
//! - A line Node's loose entry check accepts but the wire type rejects (an unknown `kind`, an extra
//!   field) is skipped on replay and in the tally, but its `seq` still advances the next `seq`. A
//!   non-integer `seq` is ignored for the next `seq` (Node would adopt it).
//! - `read_session_log` takes the limit as a `usize` (the wire clamps it to 1..=500); the tool
//!   tally keeps first-seen order in a vector of pairs, as the JS `Map` does.
//! - Failures other than "not found" while reading are returned as [`SessionLogError::Io`]; Node
//!   rethrows the raw error.
//!
//! Node cases ported (`companySessionLog.test.ts`):
//! - "appends one timestamped JSON line per entry with a contiguous seq"
//! - "continues the seq and keeps history when a new instance reopens the log"
//! - "replays only the newest limit entries, oldest first"
//! - "replays an unknown session as an empty log"
//! - "accepts only session ids that are safe as file names"
//! - "coalesces text at paragraph breaks and holds the rest until flushed"
//! - "keeps the epochs of text apart and flushes the first run before the second"
//! - "keeps held text ahead of a later non-text entry"
//! - "splits an unbroken run into pieces of at most 1500 code units without splitting a surrogate pair"
//! - "clips a stored entry to 4000 characters"
//! - "pushes each entry only after it is on disk, in seq order"
//! - "does not consume a sequence number when an append fails"
//! - "starts a fresh line after a torn tail and skips the fragment on replay"
//! - "trims to the newest whole lines once the log passes 2 MiB"
//! - "tallies each tool call once from its start entry, and each skill read by its name"
//! - "tallies an unknown session as no calls"

mod entries;
mod log;
#[cfg(test)]
mod tests;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use pa_protocol::messages::{CompanySessionLogEntry, CompanySessionLogEntryKind};

use crate::company::state::CompanyError;
use crate::company::store::FileStore;
use entries::parse_entries;
pub use log::{
    EntryHook, SessionLog, SessionLogContext, SessionLogInput, SessionLogOptions, WriteErrorHook,
};

/// Directory under the workspace namespace that holds one log per session.
pub const COMPANY_SESSION_LOG_DIR: &str = "logs";
/// Entries a replay returns when the client names no limit.
pub const SESSION_LOG_DEFAULT_LIMIT: usize = 200;
/// Most entries one replay returns.
pub const SESSION_LOG_MAX_LIMIT: usize = 500;
/// Prefix of the `text` a `read` of a skill logs, so the skill name stays in the log.
pub const SKILL_READ_LOG_PREFIX: &str = "skill://";

/// Why a read or an erase of a log failed.
#[derive(Debug)]
pub enum SessionLogError {
    /// The session id is not a safe file name (`session_log_invalid`).
    Company(CompanyError),
    /// The file system failed for a reason other than "not found".
    Io(io::Error),
}

impl fmt::Display for SessionLogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Company(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SessionLogError {}

impl From<CompanyError> for SessionLogError {
    fn from(error: CompanyError) -> Self {
        Self::Company(error)
    }
}

impl From<io::Error> for SessionLogError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Tool calls one session made, counted from its durable log.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionToolTally {
    /// Calls per tool name, `read` included, in first-seen order.
    pub tools: Vec<(String, usize)>,
    /// Reads per skill name, from `read` calls of a `skill://` URL, in first-seen order.
    pub skills: Vec<(String, usize)>,
}

/// `sessionLogDirectory`.
#[must_use]
pub fn session_log_directory(namespace_dir: &Path) -> PathBuf {
    namespace_dir.join(COMPANY_SESSION_LOG_DIR)
}

/// `isSessionLogId`: 1 to 128 of `A-Z a-z 0-9 _ -`.
#[must_use]
pub fn is_session_log_id(session_id: &str) -> bool {
    (1..=128).contains(&session_id.len())
        && session_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn session_log_path(directory: &Path, session_id: &str) -> Result<PathBuf, CompanyError> {
    if !is_session_log_id(session_id) {
        return Err(CompanyError::new(
            "session_log_invalid",
            format!("Not a session id: {session_id}"),
        ));
    }
    Ok(directory.join(format!("{session_id}.jsonl")))
}

/// The newest `limit` entries of one session's log, oldest first. An unknown session has an empty
/// log.
///
/// # Errors
/// [`SessionLogError::Company`] for an unsafe id, [`SessionLogError::Io`] when the file cannot be read.
pub fn read_session_log(
    fs: &impl FileStore,
    directory: &Path,
    session_id: &str,
    limit: usize,
) -> Result<Vec<CompanySessionLogEntry>, SessionLogError> {
    let path = session_log_path(directory, session_id)?;
    let mut entries = parse_entries(&log::read_log_file(fs, &path)?);
    let skip = entries.len().saturating_sub(limit);
    Ok(entries.split_off(skip))
}

/// Erase one session's board log; a log that is not there is already erased.
///
/// # Errors
/// [`SessionLogError::Company`] for an unsafe id, [`SessionLogError::Io`] when the delete fails.
pub fn remove_session_log(
    fs: &impl FileStore,
    directory: &Path,
    session_id: &str,
) -> Result<(), SessionLogError> {
    let path = session_log_path(directory, session_id)?;
    match fs.remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn bump(counts: &mut Vec<(String, usize)>, name: &str) {
    match counts.iter_mut().find(|(known, _)| known == name) {
        Some(slot) => slot.1 += 1,
        None => counts.push((name.to_owned(), 1)),
    }
}

/// Count one session's tool calls from its log, the one record that survives a restart. A call is
/// its start entry, which has no `ok`; a failed call is also logged on its end with `ok: false`, so
/// those are skipped and each call counts once. A log trimmed for size counts only the entries it
/// still keeps.
///
/// # Errors
/// As [`read_session_log`].
pub fn tally_session_tools(
    fs: &impl FileStore,
    directory: &Path,
    session_id: &str,
) -> Result<SessionToolTally, SessionLogError> {
    let mut tally = SessionToolTally::default();
    for entry in read_session_log(fs, directory, session_id, usize::MAX)? {
        let Some(tool) = entry.tool_name.as_deref() else {
            continue;
        };
        if entry.kind != CompanySessionLogEntryKind::Tool || entry.ok.is_some() {
            continue;
        }
        bump(&mut tally.tools, tool);
        if tool == "read"
            && let Some(skill) = entry.text.strip_prefix(SKILL_READ_LOG_PREFIX)
            && !skill.is_empty()
        {
            bump(&mut tally.skills, skill);
        }
    }
    Ok(tally)
}
