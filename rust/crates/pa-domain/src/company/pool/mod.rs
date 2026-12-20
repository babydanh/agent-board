//! The company session pool, ported from `server/src/company/sessionPool.ts` (task 3.9,
//! port-only, design §12b.2 P): the bounded set of logical company sessions. It answers "may this
//! work start, and on which session?" without starting anything: state transitions belong to the
//! coordinator, the pool only decides and hands back the records the caller must commit.
//!
//! Three bounds shape every answer: `max_retained_sessions` counts HOT and WARM sessions
//! (archiving frees a slot, never a transcript); `max_live_runners` counts sessions with a live
//! process behind them (parking releases one); eviction never touches a session that is live,
//! running, awaiting input or pinned. When nothing is evictable the answer is an explicit
//! `pool_full` / `live_limit` queue decision naming the blockers.
//!
//! Scope: per folder. One [`SessionPool`] is the in-memory view of one company namespace's
//! sessions (the coordinator upserts them from the durable state); it is not per Node generation
//! or per socket, and the durable state stays the authority.
//!
//! Decisions (differences from Node):
//! - The clock is an argument (`now_ms`, milliseconds since the epoch) of [`SessionPool::plan_park`]
//!   and [`SessionPool::park_candidates`] instead of an injected `now()` closure; the rest of the
//!   pool never reads a clock.
//! - Node's partial `limits` option is a full [`PoolLimits`]; callers write
//!   `PoolLimits { max_live_runners: 1, ..DEFAULT_POOL_LIMITS }`.
//! - `Date.parse` is [`parse_iso_millis`]: ISO 8601 `YYYY-MM-DD` with an optional
//!   `THH:MM[:SS[.fff…]]` and `Z` / `±HH:MM`. A date-time without an offset (local time in
//!   Node) and every other format is "not a number", which keeps Node's NaN outcomes: never idle
//!   long enough, never a park candidate, and an unordered pair in a sort.
//! - Sessions keep Node's `Map` insertion order (an upsert of a known id keeps its position), so
//!   `blocked_by` lists and candidate ties come out in Node's order.
//!
//! Node cases ported (`companySessionPool.test.ts`, 20):
//! - "allocates while the pool is below the retained limit"
//! - "reuses an idle session of the same workstream without restarting it"
//! - "bumps the epoch when it reopens a parked session on its own native history"
//! - "never hijacks a session that is busy or waiting on the user"
//! - "offers the oldest parked session when the pool is full"
//! - "reports the runner limit before suggesting an archive that would not help"
//! - "allocates after the live-runner limit is raised"
//! - "refuses to evict a session that is live, running, or awaiting input"
//! - "refuses to evict a pinned parked session"
//! - "never archives a parked session before its handoff is stored"
//! - "keeps a parked session that still has a pending question"
//! - "frees the retained slot once the handoff is stored and the session is archived"
//! - "exchanges an archived session for a parked one without losing either id"
//! - "drops an archived session from the hot view without freeing its retained slot"
//! - "queues new work when every runner is busy"
//! - "admits work that only needs a retained slot while all runners are busy"
//! - "counts a paused session as live but a parked one as free"
//! - "parks an idle session only after the idle threshold"
//! - "refuses to park a session with a pending question or an attached terminal"
//! - "ranks park candidates oldest first and never lists one that is still busy"
//!
//! `companySessionLifecycle.test.ts` drives the coordinator, not the pool; none of its cases is
//! pure pool logic, so none is ported here.

mod decide;
mod iso;
#[cfg(test)]
mod tests;

use std::cmp::Ordering;
use std::collections::BTreeSet;

use pa_protocol::messages::{
    CompanyRole, CompanySession, CompanySessionStatus, Question, QuestionStatus,
};

use crate::company::state::CompanyError;

pub use iso::parse_iso_millis;

/// `COMPANY_MAX_RETAINED_SESSIONS`.
pub const COMPANY_MAX_RETAINED_SESSIONS: usize = 10;
/// `COMPANY_MAX_LIVE_RUNNERS`.
pub const COMPANY_MAX_LIVE_RUNNERS: usize = 4;
/// `COMPANY_IDLE_PARK_SECONDS`.
pub const COMPANY_IDLE_PARK_SECONDS: i64 = 120;

/// The three bounds of a pool (`PoolLimits`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolLimits {
    /// HOT and WARM (not archived) sessions the pool keeps.
    pub max_retained_sessions: usize,
    /// Sessions with a live process behind them.
    pub max_live_runners: usize,
    /// Seconds an idle session waits before it may park.
    pub idle_park_seconds: i64,
}

/// `DEFAULT_POOL_LIMITS`.
pub const DEFAULT_POOL_LIMITS: PoolLimits = PoolLimits {
    max_retained_sessions: COMPANY_MAX_RETAINED_SESSIONS,
    max_live_runners: COMPANY_MAX_LIVE_RUNNERS,
    idle_park_seconds: COMPANY_IDLE_PARK_SECONDS,
};

/// Whether a session currently holds a live process (`sessionHoldsRunner`). Shared with the
/// scheduler, which counts runners before it hands out work.
#[must_use]
pub fn session_holds_runner(session: &CompanySession) -> bool {
    matches!(
        session.status,
        CompanySessionStatus::Starting
            | CompanySessionStatus::Idle
            | CompanySessionStatus::Busy
            | CompanySessionStatus::WaitingInput
            | CompanySessionStatus::Pausing
            | CompanySessionStatus::Paused
            | CompanySessionStatus::Stopping
    )
}

/// Whether a workstream belongs to a squad (`isSquadWorkstream`), whether opened now or before.
#[must_use]
pub fn is_squad_workstream(workstream_id: &str) -> bool {
    workstream_id.starts_with("squad-") || workstream_id.starts_with("squad:")
}

/// Only an `idle` session may park on the pool's own decision.
fn parkable(session: &CompanySession) -> bool {
    session.status == CompanySessionStatus::Idle
}

/// A parked session reopens on its own native file; an idle one is handed straight over. Busy,
/// waiting and transitional sessions are never hijacked.
fn reusable(session: &CompanySession) -> bool {
    matches!(
        session.status,
        CompanySessionStatus::Idle | CompanySessionStatus::Parked
    )
}

/// Only a session with no live process may be archived automatically; `stopped`, `crashed`
/// and `paused` are outcomes the user may still want to read or restart.
fn archivable(session: &CompanySession) -> bool {
    session.status == CompanySessionStatus::Parked
}

fn retained(session: &CompanySession) -> bool {
    session.status != CompanySessionStatus::Archived
}

/// Why a session may not park (`ParkRefusal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParkRefusal {
    /// `has_active_task`.
    HasActiveTask,
    /// `pending_question`.
    PendingQuestion,
    /// `terminal_attached`.
    TerminalAttached,
    /// `not_idle_long_enough`.
    NotIdleLongEnough,
    /// `status_not_parkable`.
    StatusNotParkable,
    /// `unknown_session`.
    UnknownSession,
}

impl ParkRefusal {
    /// Node's reason string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HasActiveTask => "has_active_task",
            Self::PendingQuestion => "pending_question",
            Self::TerminalAttached => "terminal_attached",
            Self::NotIdleLongEnough => "not_idle_long_enough",
            Self::StatusNotParkable => "status_not_parkable",
            Self::UnknownSession => "unknown_session",
        }
    }
}

/// `ParkDecision`: `{ park: true }` or a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParkDecision {
    /// The session may park now.
    Park,
    /// The session keeps its runner.
    Refuse(ParkRefusal),
}

/// Why a session may not be archived (`ArchiveRefusal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveRefusal {
    /// `unknown_session`.
    UnknownSession,
    /// `not_parked`.
    NotParked,
    /// `has_active_task`.
    HasActiveTask,
    /// `pending_question`.
    PendingQuestion,
    /// `pinned`.
    Pinned,
    /// `handoff_not_stored`.
    HandoffNotStored,
}

impl ArchiveRefusal {
    /// Node's reason string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownSession => "unknown_session",
            Self::NotParked => "not_parked",
            Self::HasActiveTask => "has_active_task",
            Self::PendingQuestion => "pending_question",
            Self::Pinned => "pinned",
            Self::HandoffNotStored => "handoff_not_stored",
        }
    }
}

/// `ArchiveDecision`: `{ archive: true }` or a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveDecision {
    /// The session may be archived now.
    Archive,
    /// The session keeps its retained slot.
    Refuse(ArchiveRefusal),
}

/// `PoolCounts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolCounts {
    /// Every session in the view.
    pub total: usize,
    /// Sessions that are not archived.
    pub retained: usize,
    /// Archived sessions.
    pub archived: usize,
    /// Retained sessions holding a runner.
    pub live: usize,
}

/// What the caller wants a session for (`SessionRequest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRequest {
    /// Role of the work.
    pub role: CompanyRole,
    /// Workstream of the work.
    pub workstream_id: String,
    /// Model the work asks for.
    pub requested_model: String,
    /// An explicit target the router already validated; reused when it fits.
    pub prefer_session_id: Option<String>,
    /// Sessions whose continuity the user pinned; never archive candidates.
    pub pinned_session_ids: Vec<String>,
    /// Whether the work needs a runner right now (`None` means yes), or may sit parked.
    pub require_live_runner: Option<bool>,
}

/// `PoolQueueCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolQueueCode {
    /// `pool_full`: every retained slot is held by a session that may not be archived.
    PoolFull,
    /// `live_limit`: every runner is in use.
    LiveLimit,
}

impl PoolQueueCode {
    /// Node's code string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PoolFull => "pool_full",
            Self::LiveLimit => "live_limit",
        }
    }
}

/// What a new session record needs (`AllocationDecisionMint`); id, code and workspace key are
/// the caller's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllocationDecisionMint {
    /// Role of the new session.
    pub role: CompanyRole,
    /// Workstream of the new session.
    pub workstream_id: String,
    /// Model of the new session.
    pub requested_model: String,
    /// `starting` when the work needs a runner, else `parked`.
    pub status: CompanySessionStatus,
}

/// `AllocationDecision`.
#[derive(Debug, Clone, PartialEq)]
pub enum AllocationDecision {
    /// Run on an existing session.
    Reuse {
        /// The session to run on (boxed: a session record dwarfs the other variants).
        session: Box<CompanySession>,
        /// The epoch the caller must run under; bumped when a parked session reopens.
        run_epoch: i64,
        /// Why (English, as Node).
        reason: String,
    },
    /// Mint a new session.
    Allocate {
        /// Parked sessions that must be archived, in the order they may be taken.
        archive_candidates: Vec<CompanySession>,
        /// Always 1 for a new session.
        run_epoch: i64,
        /// Why (English, as Node).
        reason: String,
        /// What the coordinator must mint.
        mint: AllocationDecisionMint,
    },
    /// Wait.
    Queue {
        /// Which bound is hit.
        code: PoolQueueCode,
        /// User-facing text, as Node.
        detail: String,
        /// Session ids standing between the request and a slot.
        blocked_by: Vec<String>,
    },
}

/// The in-memory pool view (`SessionPool`).
#[derive(Debug, Clone)]
pub struct SessionPool {
    limits: PoolLimits,
    /// Insertion-ordered, as Node's `Map`.
    sessions: Vec<CompanySession>,
    pinned: BTreeSet<String>,
}

impl SessionPool {
    /// An empty pool with these limits.
    #[must_use]
    pub fn new(limits: PoolLimits) -> Self {
        Self {
            limits,
            sessions: Vec::new(),
            pinned: BTreeSet::new(),
        }
    }

    /// `setLiveRunnerLimits`.
    pub fn set_live_runner_limits(
        &mut self,
        max_live_runners: usize,
        max_retained_sessions: usize,
    ) {
        self.limits.max_live_runners = max_live_runners;
        self.limits.max_retained_sessions = max_retained_sessions;
    }

    /// Insert or replace a session record from the durable state; a known id keeps its position.
    pub fn upsert(&mut self, session: CompanySession) {
        match self
            .sessions
            .iter_mut()
            .find(|known| known.id == session.id)
        {
            Some(slot) => *slot = session,
            None => self.sessions.push(session),
        }
    }

    /// Drop a session from the pool view; the caller's state remains the authority.
    pub fn remove(&mut self, session_id: &str) {
        self.sessions.retain(|session| session.id != session_id);
    }

    /// Pin continuity so the slot survives eviction pressure.
    pub fn pin(&mut self, session_id: &str) {
        self.pinned.insert(session_id.to_owned());
    }

    /// Release a pin.
    pub fn unpin(&mut self, session_id: &str) {
        self.pinned.remove(session_id);
    }

    /// Whether the session is pinned.
    #[must_use]
    pub fn is_pinned(&self, session_id: &str) -> bool {
        self.pinned.contains(session_id)
    }

    /// The session with this id.
    #[must_use]
    pub fn get(&self, session_id: &str) -> Option<&CompanySession> {
        self.sessions
            .iter()
            .find(|session| session.id == session_id)
    }

    /// Every session, in insertion order.
    #[must_use]
    pub fn list(&self) -> &[CompanySession] {
        &self.sessions
    }

    /// `counts`.
    #[must_use]
    pub fn counts(&self) -> PoolCounts {
        let retained = self.retained_sessions().count();
        PoolCounts {
            total: self.sessions.len(),
            retained,
            archived: self.sessions.len() - retained,
            live: self.live_count(),
        }
    }

    /// Live runners in use; a parked or archived session holds none.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.retained_sessions()
            .filter(|session| session_holds_runner(session))
            .count()
    }

    fn retained_sessions(&self) -> impl Iterator<Item = &CompanySession> {
        self.sessions.iter().filter(|session| retained(session))
    }
}
