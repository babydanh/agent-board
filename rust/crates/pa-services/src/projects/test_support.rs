//! Fakes and fixtures shared by the projects tests.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pa_protocol::messages::LedgerOverlapScan;

use crate::ledger::db::{EventRow, Events, PendingRow, SessionRow};
use crate::ledger::git::RepoScan;
use crate::ledger::process::{RunOptions, RunResult};

use super::progress::TranscriptFacts;
use super::tree::{Fut, TreeSource};

/// A fresh directory under the system temp dir, removed on drop.
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pa-projects-{name}-{}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The real path, as git and the store report it: the temp dir can be an 8.3 alias
        // (Windows runners) or sit behind a symlink (/var -> /private/var on macOS).
        let real = std::fs::canonicalize(&dir).unwrap();
        let text = real.to_string_lossy();
        Self(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// `path.join(root, …)` as text.
    pub(crate) fn join(&self, parts: &[&str]) -> String {
        let mut path = self.0.clone();
        for part in parts {
            path.push(part);
        }
        path.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `sessionRow` of ledgerFixtures.ts: a live main session with nothing else known.
pub(crate) fn session_row(id: &str) -> SessionRow {
    SessionRow {
        session_id: id.to_owned(),
        agent_kind: Some("main".to_owned()),
        ..SessionRow::default()
    }
}

pub(crate) fn ok(stdout: &str) -> RunResult {
    RunResult {
        ok: true,
        code: Some(0),
        stdout: stdout.to_owned(),
        stderr: String::new(),
        timed_out: false,
        truncated: false,
    }
}

type GitFake = Box<dyn Fn(&str, &[&str]) -> RunResult + Send + Sync>;
type RepoFake = Box<dyn Fn(&str) -> RepoScan + Send + Sync>;
type FactsFake = Box<dyn Fn(&str) -> TranscriptFacts + Send + Sync>;

/// A tree source whose every input is set by the test.
pub(crate) struct FakeSource {
    pub(crate) sessions: Mutex<Vec<SessionRow>>,
    pub(crate) events: Vec<EventRow>,
    pub(crate) pending: Vec<PendingRow>,
    pub(crate) git: GitFake,
    pub(crate) repo: RepoFake,
    pub(crate) repos_listed: Option<Vec<String>>,
    pub(crate) overlap: Vec<LedgerOverlapScan>,
    pub(crate) alive: Option<fn(i64) -> bool>,
    pub(crate) board: Option<fn(&str) -> Option<String>>,
    pub(crate) facts: Option<FactsFake>,
    /// Repos read and transcripts asked for, in call order.
    pub(crate) scanned: Mutex<Vec<String>>,
    pub(crate) facts_read: Mutex<Vec<String>>,
}

impl Default for FakeSource {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(Vec::new()),
            events: Vec::new(),
            pending: Vec::new(),
            git: Box::new(|_, _| ok("")),
            repo: Box::new(|_| RepoScan::NotRepo),
            repos_listed: None,
            overlap: Vec::new(),
            alive: None,
            board: None,
            facts: None,
            scanned: Mutex::new(Vec::new()),
            facts_read: Mutex::new(Vec::new()),
        }
    }
}

impl FakeSource {
    pub(crate) fn with_sessions(rows: Vec<SessionRow>) -> Self {
        Self {
            sessions: Mutex::new(rows),
            ..Self::default()
        }
    }
}

impl TreeSource for FakeSource {
    fn session_rows(&self) -> Vec<SessionRow> {
        self.sessions.lock().unwrap().clone()
    }

    fn event_rows(&self, _since: &str) -> Events {
        self.events.clone().into()
    }

    fn pending_rows(&self) -> Vec<PendingRow> {
        self.pending.clone()
    }

    fn git<'a>(
        &'a self,
        cwd: &'a str,
        args: &'a [&'a str],
        _options: &'a RunOptions<'a>,
    ) -> Fut<'a, RunResult> {
        let result = (self.git)(cwd, args);
        Box::pin(async move { result })
    }

    fn read_repo<'a>(&'a self, repo: &'a str) -> Fut<'a, RepoScan> {
        self.scanned.lock().unwrap().push(repo.to_owned());
        let scan = (self.repo)(repo);
        Box::pin(async move { scan })
    }

    fn list_repos<'a>(&'a self, _folder: &'a str) -> Option<Fut<'a, Vec<String>>> {
        let listed = self.repos_listed.clone()?;
        Some(Box::pin(async move { listed }))
    }

    fn overlap_scans(&self) -> Fut<'_, Vec<LedgerOverlapScan>> {
        let scans = self.overlap.clone();
        Box::pin(async move { scans })
    }

    fn is_alive(&self, pid: i64, _row: &SessionRow) -> Option<bool> {
        self.alive.map(|alive| alive(pid))
    }

    fn board_session_for(&self, native_session_id: &str) -> Option<String> {
        self.board.and_then(|board| board(native_session_id))
    }

    fn session_facts<'a>(&'a self, file: &'a str) -> Option<Fut<'a, TranscriptFacts>> {
        let facts = self.facts.as_ref()?;
        self.facts_read.lock().unwrap().push(file.to_owned());
        let read = facts(file);
        Some(Box::pin(async move { read }))
    }
}
