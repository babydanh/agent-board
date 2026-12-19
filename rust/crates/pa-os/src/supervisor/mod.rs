//! Process supervisor: lineage-checked ownership of child processes, and the
//! lifecycle safety around them. A port of `server/src/company/processSupervisor.ts`.
//!
//! A PID is not an identity. The OS reuses PIDs, so "kill 1234" issued after a
//! crash can land on a stranger's process, including one running the very same
//! image. Every kill is therefore gated on evidence: the OS must still report
//! the start time recorded when the process was tracked, and the same image.
//! The verdicts are deliberately few ([`Verdict`]): `Owned` is the only state in
//! which anything is signalled; `Conflict` (proven NOT ours) and `Unproven` (the
//! OS would not tell) are refusals that leave the process alone.
//!
//! A verified tree is taken down three ways:
//! - **Windows Job Object** with kill-on-close, one per tracked tree (owner role
//!   only). Job membership is a kernel fact, not a number, so a job can never
//!   hold a stranger. [`ProcessSupervisor::kill`] terminates the job; when the
//!   supervisor itself goes away (dropped, crashed, killed) the kernel closes
//!   the handle and the tree dies with it (TC-JOB-01).
//! - **POSIX process group**, when the tracked process leads its own group
//!   (spawn it with `CommandExt::process_group(0)`) and it is not this process'
//!   own group.
//! - **Parent chain**: descendants found by walking parent PIDs down from the
//!   verified root. A link counts only when the child started no earlier than
//!   its parent; an "older child" means the parent PID was recycled after the
//!   child was born, so that branch belongs to somebody else and is skipped.
//!   This replaces Node's `taskkill /T`, which trusts parent PIDs blindly.
//!
//! The lifecycle operations are ordered so a crash never becomes a silent
//! retry: [`ProcessSupervisor::pause`] aborts and waits for quiescence without
//! killing; [`ProcessSupervisor::restart`] quiesces, persists, closes the PTY and
//! only then terminates the tree and bumps the run epoch;
//! [`ProcessSupervisor::dispose`] stops the bridge first under a bounded grace
//! and only then forces an owned-tree kill. The supervisor never spawns, so a
//! killed run stays killed until the caller starts a new generation.
//!
//! Explicit operations never kill more than Node did: releasing a PID, reaping
//! an exit, detaching a follower and the end of a dispose *disarm* the job (the
//! tree keeps running) before dropping it. Only the supervisor's own death
//! fires kill-on-close, with one exception: a job Windows refuses to disarm is
//! leaked still armed, so its tree dies when this process exits.
//!
//! The API is synchronous where it only reads the OS and async where it waits
//! (ports, grace periods). The sync calls read the OS on the caller's thread;
//! the async ones read and signal it on Tokio's blocking pool (`ps`/`kill`
//! spawns, table walks), so they need a Tokio runtime and never hold one of
//! its workers. The supervisor is `Send + Sync`; share it with an `Arc`. Port
//! callbacks run with no internal lock held.

mod engine;
mod os;
#[cfg(any(unix, test))]
mod procfs;
#[cfg(test)]
mod tests;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

pub use engine::{PendingCapture, ProcessSupervisor};
pub use os::{
    Containment, NativeOs, ParentLink, ProbeResult, ProcessIdentity, ProcessOs,
    START_TIME_TOLERANCE_MS, Signal, SignalTarget, StartTimeSource,
};

/// Cooperative bridge shutdown budget before a forced owned-tree kill.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// Polite-signal to forced-kill escalation window for a verified-owned tree.
pub const TERMINATE_GRACE: Duration = Duration::from_millis(1_500);
/// How long a pause waits for native tools and children to go quiet.
pub const QUIESCE_TIMEOUT: Duration = Duration::from_secs(30);
/// Poll interval of every wait loop in this module.
pub const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Bound of every external command this module runs (`ps`, `kill`).
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// What the supervisor can prove about a tracked PID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Proven ours: the only state in which anything is signalled.
    Owned,
    /// Was proven ours and has been terminated by this call.
    Terminated,
    /// Already exited; nothing to do, nothing killed.
    Gone,
    /// Proven NOT ours (recycled PID or a foreign process).
    Conflict,
    /// The platform would not tell; refused.
    Unproven,
}

/// Whether this supervisor owns the processes it tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Owns its processes: may contain and terminate them.
    Owner,
    /// Mirrors another owner's runs: never contains, never signals.
    Follower,
}

/// Lifecycle state of a supervised run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// Registered, or resumed without a live process (the caller relaunches).
    Starting,
    /// Resumed with a verified live process.
    Running,
    /// Pause in progress.
    Pausing,
    /// Quiesced; nothing was killed.
    Paused,
    /// Kill or restart in progress.
    Stopping,
    /// Terminated or exited.
    Stopped,
    /// Found by reconciliation after its owner died.
    Crashed,
    /// Needs a human: see [`RunRecord::blocked_reason`].
    Blocked,
}

/// Why a run is [`RunState::Blocked`]. `code` is the Node code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedReason {
    /// Stable code, e.g. `ownership_conflict`, `quiesce_timeout`.
    pub code: &'static str,
    /// Human-readable detail.
    pub message: String,
}

/// A tracked process, as recorded when it was tracked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedProcessRef {
    /// Process id.
    pub pid: u32,
    /// Executable image (basename) the process was started as.
    pub image_name: String,
    /// When the supervisor started tracking it.
    pub spawned_at: SystemTime,
    /// OS start time in ms since the Unix epoch; `None` when never obtained.
    pub start_time_ms: Option<u64>,
    /// POSIX process group, when the platform reports one.
    pub process_group_id: Option<u32>,
}

/// Snapshot of one supervised run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    /// Run id.
    pub run_id: String,
    /// Session the run belongs to.
    pub session_id: String,
    /// Generation counter; bumped by kill, restart and resume.
    pub run_epoch: u64,
    /// Lifecycle state.
    pub state: RunState,
    /// Live process, if any.
    pub pid: Option<u32>,
    /// Image of the run's process.
    pub image_name: Option<String>,
    /// When the run was registered.
    pub started_at: SystemTime,
    /// Last state change.
    pub updated_at: SystemTime,
    /// Set while [`RunState::Blocked`].
    pub blocked_reason: Option<BlockedReason>,
    /// Whether the attempt ended without being asked to.
    pub interrupted: bool,
    /// Why it was interrupted (`killed`, `restart`, `signal 9`, ...).
    pub interruption_reason: Option<String>,
}

/// Boxed future returned by [`RunPorts`].
pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PortError>> + Send + 'a>>;
/// Error of a [`RunPorts`] call.
pub type PortError = Box<dyn std::error::Error + Send + Sync>;

/// The native side of one run as the supervisor needs it. The caller wires
/// these to the runner and the PTY; the supervisor never touches either itself.
pub trait RunPorts: Send + Sync {
    /// Flushes the run snapshot; a restart does not go on before it succeeds.
    fn persist<'a>(&'a self, _run: &'a RunRecord) -> PortFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    /// Bounded bridge shutdown; success means the native side is down.
    fn shutdown_bridge(&self, run_epoch: u64) -> PortFuture<'_, ()>;
    /// Cooperative abort of the active native generation.
    fn abort(&self, run_epoch: u64) -> PortFuture<'_, ()>;
    /// Releases the run's PTY.
    fn close_pty(&self, run_epoch: u64) -> PortFuture<'_, ()>;
    /// True only when no tool, child or queued request is still running.
    fn is_quiescent(&self, run_epoch: u64) -> PortFuture<'_, bool>;
}

/// Ports that do nothing and are always quiescent.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopPorts;

impl RunPorts for NoopPorts {
    fn shutdown_bridge(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn abort(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn close_pty(&self, _run_epoch: u64) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn is_quiescent(&self, _run_epoch: u64) -> PortFuture<'_, bool> {
        Box::pin(async { Ok(true) })
    }
}

/// Input of [`ProcessSupervisor::register_run`].
pub struct RegisterRun {
    /// Run id; must not be supervised yet.
    pub run_id: String,
    /// Session id.
    pub session_id: String,
    /// Starting epoch.
    pub run_epoch: u64,
    /// The run's process.
    pub pid: u32,
    /// Image the process was started as.
    pub image_name: String,
    /// Start time, when the spawn site already read one.
    pub start_time_ms: Option<u64>,
    /// Native ports; [`NoopPorts`] when `None`.
    pub ports: Option<Arc<dyn RunPorts>>,
}

/// A run as persisted by a previous owner, for [`ProcessSupervisor::reconcile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedRun {
    /// Run id.
    pub run_id: String,
    /// Session id.
    pub session_id: String,
    /// Persisted epoch.
    pub run_epoch: u64,
    /// Persisted PID.
    pub pid: Option<u32>,
    /// Persisted image.
    pub image_name: Option<String>,
    /// Persisted start time; without it a PID is no proof at all.
    pub start_time_ms: Option<u64>,
    /// Persisted state.
    pub state: Option<RunState>,
}

/// A run the supervisor refused to touch, or a step that did not go cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// Run id.
    pub run_id: String,
    /// `ownership_conflict`, `ownership_unproven`, `shutdown_timeout` or `pty_close_failed`.
    pub code: &'static str,
    /// Human-readable detail.
    pub message: String,
}

/// Result of [`ProcessSupervisor::dispose`] and [`ProcessSupervisor::detach_follower`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownReport {
    /// Role the supervisor shut down in.
    pub role: Role,
    /// Runs present when the shutdown pass finished.
    pub runs_inspected: usize,
    /// Runs whose process was terminated or already gone.
    pub terminated: Vec<String>,
    /// Refusals and non-fatal step failures.
    pub blocked: Vec<Refusal>,
    /// Runs left alone (already exited, or a follower's).
    pub skipped: Vec<String>,
    /// Run and process handles dropped.
    pub handles_released: usize,
}

/// Result of [`ProcessSupervisor::reconcile`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReconcileReport {
    /// Runs whose process is gone.
    pub crashed: Vec<String>,
    /// Runs whose PID could not be proven ours.
    pub blocked: Vec<Refusal>,
    /// Runs proven ours and supervised again (state `Crashed`).
    pub owned: Vec<String>,
    /// Runs that were active when the previous owner died.
    pub interrupted: Vec<String>,
}

/// Everything the supervisor holds, so a caller can assert a clean baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Resources {
    /// Tracked processes.
    pub tracked_processes: usize,
    /// Supervised runs.
    pub runs: usize,
    /// Pending [`ProcessSupervisor::await_exit`] calls.
    pub exit_waiters: usize,
    /// Tracked trees held in a kill-on-close containment (Windows jobs).
    pub contained_trees: usize,
}

/// How a run's process ended, for [`ProcessSupervisor::notify_exit`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExitDetail {
    /// Exit code, when it exited.
    pub exit_code: Option<i32>,
    /// Signal number, when it was signalled.
    pub signal: Option<i32>,
    /// A planned stop: not counted as an interruption.
    pub expected: bool,
}

/// Construction options; `Default` is the native OS, owner role, Node's timings.
pub struct SupervisorOptions {
    /// OS seam; [`NativeOs`] when `None`.
    pub os: Option<Arc<dyn ProcessOs>>,
    /// Owner or follower.
    pub role: Role,
    /// Bridge shutdown grace of [`ProcessSupervisor::dispose`].
    pub shutdown_grace: Duration,
    /// Polite-to-forced kill window.
    pub terminate_grace: Duration,
    /// Default pause/restart quiescence deadline.
    pub quiesce_timeout: Duration,
}

impl Default for SupervisorOptions {
    fn default() -> Self {
        Self {
            os: None,
            role: Role::Owner,
            shutdown_grace: SHUTDOWN_GRACE,
            terminate_grace: TERMINATE_GRACE,
            quiesce_timeout: QUIESCE_TIMEOUT,
        }
    }
}

/// Why a supervisor operation was refused; [`SupervisorError::code`] is the Node code.
#[derive(Debug)]
pub enum SupervisorError {
    /// No run with this id.
    RunNotFound {
        /// Run id.
        run_id: String,
    },
    /// The caller's epoch is not the run's current one.
    StaleEpoch {
        /// Run id.
        run_id: String,
        /// The run's epoch.
        current: u64,
        /// The epoch the caller passed.
        given: u64,
    },
    /// The run id is already supervised.
    AlreadyRegistered {
        /// Run id.
        run_id: String,
    },
    /// The live PID is proven not to be the run's process.
    OwnershipConflict {
        /// Run id.
        run_id: String,
        /// `killed` or `restart`.
        action: &'static str,
    },
    /// The OS would not prove the live PID is the run's process.
    OwnershipUnproven {
        /// Run id.
        run_id: String,
        /// `killed` or `restart`.
        action: &'static str,
    },
    /// Pause could not abort the run or read its quiescence.
    PauseFailed {
        /// Run id.
        run_id: String,
        /// The port's error.
        source: PortError,
    },
}

impl SupervisorError {
    /// The Node `CompanyError` code of this error.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::RunNotFound { .. } => "company_run_not_found",
            Self::StaleEpoch { .. } => "stale_run_epoch",
            Self::AlreadyRegistered { .. } => "company_run_already_registered",
            Self::OwnershipConflict { .. } => "ownership_conflict",
            Self::OwnershipUnproven { .. } => "ownership_unproven",
            Self::PauseFailed { .. } => "company_pause_failed",
        }
    }
}

impl fmt::Display for SupervisorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RunNotFound { run_id } => write!(f, "Unknown company run: {run_id}"),
            Self::StaleEpoch {
                run_id,
                current,
                given,
            } => {
                write!(f, "Run {run_id} is at epoch {current}, not {given}.")
            }
            Self::AlreadyRegistered { run_id } => write!(f, "Run {run_id} is already supervised"),
            Self::OwnershipConflict { run_id, action }
            | Self::OwnershipUnproven { run_id, action } => {
                write!(
                    f,
                    "Run {run_id} was not {action}: process ownership could not be proven."
                )
            }
            Self::PauseFailed { run_id, source } => {
                write!(f, "Pause could not abort run {run_id}: {source}")
            }
        }
    }
}

impl std::error::Error for SupervisorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PauseFailed { source, .. } => Some(source.as_ref()),
            _ => None,
        }
    }
}
