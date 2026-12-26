//! The real tree source of the projects engine: the ledger's activity database (read through the
//! tree's own read-only reader) and git runner, its cached repo scans and overlap scans, the
//! liveness of a session's own process, the board sessions Node's open folders run, and transcript
//! facts. Each caller passes the options Node's caller passes (`ProjectTreeOptions`).

use std::sync::{Arc, Mutex, PoisonError};

use pa_protocol::messages::LedgerOverlapScan;

use crate::ledger::Ledger;
use crate::ledger::db::{EventRow, Events, PendingRow, SessionRow, Source};
use crate::ledger::git::{Git, RepoScan, read_repo};
use crate::ledger::process::{RunOptions, RunResult};

use super::ports::NodeReplica;
use super::progress::{SessionFacts, TranscriptFacts};
use super::session_stop::{probe, session_alive};
use super::tree::{Fut, TreeSource};

/// The ledger as the projects engine reads it.
pub(crate) struct LedgerLink {
    pub(crate) ledger: Arc<Ledger>,
    db: Arc<Mutex<Source>>,
    git: Git,
    /// Set on every program the engine runs (test seam: an isolated git config); empty in production.
    env: Vec<(String, String)>,
}

impl LedgerLink {
    pub(crate) fn new(ledger: Arc<Ledger>, env: Vec<(String, String)>) -> Self {
        let (db, git) = ledger.tree_reader();
        Self {
            ledger,
            db,
            git,
            env,
        }
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Source> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The ledger's sessions, live and ended, as written.
    pub(crate) fn session_rows(&self) -> Vec<SessionRow> {
        self.db().session_rows()
    }

    /// `session_rows` read now, for a command that stops or wakes one.
    pub(crate) fn fresh_session_rows(&self) -> Vec<SessionRow> {
        self.db().fresh_session_rows()
    }

    /// `eventRows(since)`, oldest first.
    pub(crate) fn event_rows(&self, since: &str) -> Events {
        self.db().event_rows(since)
    }

    /// The edits of `event_rows(since)` a diff of `checkout` names authors from.
    pub(crate) fn checkout_edits(&self, since: &str, checkout: &str) -> Vec<EventRow> {
        self.db().checkout_edits(since, checkout)
    }
}

/// Which of the tree options a caller passes, besides the ledger and git.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// The handler's tree: every option.
    Full,
    /// `warm`: the ledger's scans and liveness, no facts or board.
    Warm,
    /// `agentSessions`: every option but the board.
    AgentSessions,
    /// `projectRuntime`'s `loadTree`: the ledger and git only.
    Runtime,
}

impl Reach {
    /// `readRepo` / `overlapScans` from the ledger's caches.
    fn scans(self) -> bool {
        self != Self::Runtime
    }

    /// `processLiveness`.
    fn alive(self) -> bool {
        self != Self::Runtime
    }

    /// `sessionFacts`.
    fn facts(self) -> bool {
        matches!(self, Self::Full | Self::AgentSessions)
    }

    /// `boardSessionFor` from the replica.
    pub(crate) fn board(self) -> bool {
        self == Self::Full
    }
}

/// One build's source.
pub(crate) struct EngineSource<'a> {
    pub(crate) link: &'a LedgerLink,
    pub(crate) facts: &'a SessionFacts,
    pub(crate) replica: Option<Arc<NodeReplica>>,
    pub(crate) reach: Reach,
}

impl TreeSource for EngineSource<'_> {
    fn session_rows(&self) -> Vec<SessionRow> {
        self.link.session_rows()
    }

    fn event_rows(&self, since: &str) -> Events {
        self.link.event_rows(since)
    }

    fn pending_rows(&self) -> Vec<PendingRow> {
        self.link.db().pending_rows()
    }

    fn git<'a>(
        &'a self,
        cwd: &'a str,
        args: &'a [&'a str],
        options: &'a RunOptions<'a>,
    ) -> Fut<'a, RunResult> {
        Box::pin(async move {
            let env: Vec<(&str, &str)> = self
                .link
                .env
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            let options = RunOptions {
                env: if env.is_empty() { options.env } else { &env },
                ..*options
            };
            self.link.git.run(cwd, args, &options).await
        })
    }

    fn read_repo<'a>(&'a self, repo: &'a str) -> Fut<'a, RepoScan> {
        if self.reach.scans() {
            return Box::pin(self.link.ledger.repo_scan(repo));
        }
        Box::pin(read_repo(&self.link.git, repo))
    }

    fn overlap_scans(&self) -> Fut<'_, Vec<LedgerOverlapScan>> {
        if self.reach.scans() {
            return Box::pin(self.link.ledger.current_overlap_scans());
        }
        Box::pin(async { Vec::new() })
    }

    fn is_alive(&self, pid: i64, row: &SessionRow) -> Option<bool> {
        self.reach.alive().then(|| session_alive(&probe(pid), row))
    }

    fn board_session_for(&self, native_session_id: &str) -> Option<String> {
        let replica = self.replica.as_ref().filter(|_| self.reach.board())?;
        replica.board_session_for(native_session_id)
    }

    fn session_facts<'a>(&'a self, file: &'a str) -> Option<Fut<'a, TranscriptFacts>> {
        self.reach
            .facts()
            .then(|| -> Fut<'a, TranscriptFacts> { Box::pin(self.facts.facts(file)) })
    }
}
