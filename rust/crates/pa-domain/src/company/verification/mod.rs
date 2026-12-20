//! The company verification runner, ported from `server/src/company/verificationRunner.ts`
//! (task 3.9, port-only, design §12b.2 P): runs a Contract's own verification commands and
//! records what actually happened.
//!
//! It runs exactly the `{executable, argv, cwd, timeoutSeconds}` tuples an approved Contract
//! declares, argv-only (no shell), rooted in the canonical workspace, under a bounded timeout, and
//! it stores stdout and stderr as artifacts BEFORE it returns. Only a real exit code of 0 is a
//! pass; a timeout, a kill, a signal, a command that could not be spawned, an unmet prerequisite
//! and a failed artifact write are failures or blocks, never a hopeful pass. Evidence carries the
//! exit code and signal exactly as the host reported them, so
//! [`crate::company::engine::evaluate_verification`] judges from those fields alone.
//!
//! Scope: per call. Every function works on the profile or command it is given plus the
//! [`VerificationContext`] the caller builds for that run (workspace root, file probes, artifact
//! store, process host, id source); nothing is kept between calls, nor per Node generation or
//! per socket.
//!
//! Decisions (differences from Node):
//! - No process is spawned here (`pa-domain` is IO-free): the host implements
//!   [`VerificationProcess`], which spawns the [`ProcessSpec`] argv-only with no stdin, enforces
//!   `timeout_ms`, captures each stream through [`OutputCapture`] (the ported `createCapture`, so
//!   the byte ceiling and the keep-draining rule are this crate's), and reports the outcome and the
//!   ISO `started_at` / `ended_at` it measured around the child. The API is synchronous.
//! - Node's `AbortSignal` is [`VerificationProcess::cancelled`] (checked before each command) and
//!   [`ProcessResult::aborted`] (a kill while running). A `spawn` that throws synchronously is
//!   `Err` from [`VerificationProcess::run`] (`verification_spawn_failed`, whose `command_id` is
//!   the executable, as in Node); an asynchronous spawn `error` event is
//!   [`ProcessResult::spawn_error`] (a `blocked` outcome).
//! - Evidence ids come from [`IdSource`] instead of `randomUUID()`.
//! - Errors are [`VerificationError`]: a [`CompanyError`] with Node's code plus the
//!   `commandId` / `exitCode` / `signal` Node's error classes carry.
//! - The wire types make Node's `!profile` and "non-string argv" checks unreachable; they are not
//!   ported. A command's `timeoutSeconds` is an integer, so `Math.ceil` is the identity.
//! - `path.isAbsolute` is `Path::has_root` (on Windows `/usr/bin/node` and `\\server\share` are
//!   absolute in Node too); workspace containment is [`resolve_workspace_target`], which needs an
//!   absolute workspace root. `String.prototype.trim` is Rust's Unicode `trim` plus U+FEFF.
//! - `verificationDiscovery.ts` is not ported: the runner does not use it (Decision: deferred to
//!   the lane that ports profile discovery).
//!
//! Node cases ported (`companyVerification.test.ts`, 20):
//! - "records a passing command with its argv, cwd and output preserved"
//! - "produces evidence the shared verdict helper accepts as passing"
//! - "passes argv literally, without a shell interpreting it"
//! - "treats a nonzero exit as a failure and keeps its stderr"
//! - "records a timeout as a failure with no exit code, never as a pass"
//! - "refuses a working directory outside the workspace and starts nothing"
//! - "refuses a working directory that escapes through a junction"
//! - "refuses a workspace-relative executable that climbs out of the workspace"
//! - "accepts an absolute system toolchain, which lives outside the workspace by design"
//! - "reports an unstartable command as blocked, not as a code failure"
//! - "returns no evidence at all when the output artifacts cannot be stored"
//! - "blocks before running anything when a prerequisite is unmet"
//! - "blocks without running anything when a declared prerequisite cannot be checked"
//! - "refuses a single approved command whose declared prerequisite is uncheckable"
//! - "runs only the profile's own commands and stops at the first failure"
//! - "runs every command when asked to keep going after a failure"
//! - "bounds captured output and records that it was truncated"
//! - "clamps an absurd declared timeout instead of running unbounded"
//! - "rejects a profile with no commands, repeated ids, or an escaping output scope"
//! - "refuses to start a profile whose command is malformed"

mod capture;
mod run;
#[cfg(test)]
mod tests;
mod validate;

use std::fmt;
use std::path::{Path, PathBuf};

use pa_protocol::messages::{VerificationCommand, VerificationEvidence};

use crate::company::engine::IdSource;
#[cfg(doc)]
use crate::company::policy::resolve_workspace_target;
use crate::company::state::CompanyError;
use crate::company::store::{CompanyStore, FileStore};

pub use capture::OutputCapture;
pub use run::{run_verification_command, run_verification_profile};
pub use validate::{VerificationProfileValidation, validate_verification_profile};

/// `COMPANY_VERIFICATION_DEFAULT_TIMEOUT_SECONDS`: used when a command declares no usable timeout.
pub const COMPANY_VERIFICATION_DEFAULT_TIMEOUT_SECONDS: i64 = 600;
/// `COMPANY_VERIFICATION_MAX_TIMEOUT_SECONDS`: the hard ceiling.
pub const COMPANY_VERIFICATION_MAX_TIMEOUT_SECONDS: i64 = 900;
/// `COMPANY_VERIFICATION_MAX_CAPTURE_BYTES`: bytes kept per stream.
pub const COMPANY_VERIFICATION_MAX_CAPTURE_BYTES: usize = 512 * 1024;
/// `COMPANY_VERIFICATION_MAX_COMMANDS`: commands one profile may declare.
pub const COMPANY_VERIFICATION_MAX_COMMANDS: usize = 32;
/// `COMPANY_VERIFICATION_OUTPUT_MEDIA_TYPE`: content type of the stored logs.
pub const COMPANY_VERIFICATION_OUTPUT_MEDIA_TYPE: &str = "text/plain; charset=utf-8";

/// The slice of the company store the runner needs (`VerificationArtifactStore`).
pub trait VerificationArtifactStore {
    /// Persists one artifact and returns its id.
    ///
    /// # Errors
    /// Any storage failure; the runner turns it into `verification_artifact_write_failed`.
    fn write_artifact(
        &mut self,
        content: &[u8],
        content_type: &str,
    ) -> Result<String, CompanyError>;
}

impl<F: FileStore, I: IdSource> VerificationArtifactStore for CompanyStore<F, I> {
    fn write_artifact(
        &mut self,
        content: &[u8],
        content_type: &str,
    ) -> Result<String, CompanyError> {
        CompanyStore::write_artifact(self, content, content_type)
    }
}

/// One child the host must start: argv-only, no shell, no stdin, in `cwd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    /// A bare name (PATH lookup), an absolute path, or a workspace path already resolved.
    pub executable: String,
    /// Passed literally, never through a shell.
    pub argv: Vec<String>,
    /// Canonical working directory inside the workspace.
    pub cwd: PathBuf,
    /// Kill the child (SIGKILL) when it runs longer than this.
    pub timeout_ms: u64,
    /// Ceiling for each [`OutputCapture`].
    pub capture_limit: usize,
}

/// What happened to the child (`ChildResult` plus its captures and timestamps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessResult {
    /// ISO time taken just before the spawn.
    pub started_at: String,
    /// ISO time taken once the pipes closed.
    pub ended_at: String,
    /// Exit code exactly as the OS reported it; `None` when the child was killed.
    pub exit_code: Option<i64>,
    /// Terminating signal name (`SIGKILL`, …), if any.
    pub signal: Option<String>,
    /// The asynchronous spawn failure (its errno code, else its message), if any.
    pub spawn_error: Option<String>,
    /// The timeout fired and the child was killed.
    pub timed_out: bool,
    /// The run was cancelled while the child ran.
    pub aborted: bool,
    /// Captured stdout.
    pub stdout: OutputCapture,
    /// Captured stderr.
    pub stderr: OutputCapture,
}

/// The process host the runner starts commands through (Node's `spawn` + `AbortSignal`).
pub trait VerificationProcess {
    /// `signal.aborted`: the run was cancelled.
    fn cancelled(&self) -> bool;
    /// Runs the child to completion (pipes closed), draining both streams into captures bounded
    /// by `spec.capture_limit`.
    ///
    /// # Errors
    /// The spawn itself threw (Node's synchronous `spawn` exception), with its message.
    fn run(&mut self, spec: &ProcessSpec) -> Result<ProcessResult, String>;
}

/// `PrerequisiteCheck`: `None` (or an empty reason) when the prerequisite holds, else why not.
pub type PrerequisiteCheck<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Everything one run needs (`VerificationContext`).
pub struct VerificationContext<'a> {
    /// Canonical workspace root (absolute). No command may start outside it.
    pub workspace_root: &'a Path,
    /// File probes for the workspace containment check.
    pub fs: &'a dyn FileStore,
    /// Where stdout/stderr artifacts are persisted.
    pub store: &'a mut dyn VerificationArtifactStore,
    /// The process host.
    pub process: &'a mut dyn VerificationProcess,
    /// Evidence ids.
    pub ids: &'a mut dyn IdSource,
    /// Overrides the hard timeout ceiling (at least 1 second).
    pub max_timeout_seconds: Option<i64>,
    /// Overrides the capture ceiling (at least 1024 bytes).
    pub max_capture_bytes: Option<usize>,
    /// Required whenever the Contract declares prerequisites.
    pub check_prerequisite: Option<PrerequisiteCheck<'a>>,
}

/// One approved command plus the Contract facts its evidence must carry.
#[derive(Debug, Clone, Copy)]
pub struct ApprovedVerificationRun<'a> {
    /// The approved command.
    pub command: &'a VerificationCommand,
    /// Criteria the evidence proves.
    pub criterion_ids: &'a [String],
    /// Declared environment prerequisites.
    pub prerequisites: &'a [String],
}

/// `VerificationStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationStatus {
    /// Every command exited 0.
    Passed,
    /// A command did not exit 0 (or produced no exit code).
    Failed,
    /// The environment stopped the run (unstartable command, prerequisite).
    Blocked,
}

impl VerificationStatus {
    /// Node's status string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
        }
    }
}

/// `VerificationCommandOutcome`.
#[derive(Debug, Clone, PartialEq)]
pub struct VerificationCommandOutcome {
    /// Verdict of this command.
    pub status: VerificationStatus,
    /// The recorded evidence.
    pub evidence: VerificationEvidence,
    /// Why, in Node's words.
    pub reason: String,
    /// stdout exceeded the capture ceiling, so the stored log is a prefix.
    pub stdout_truncated: bool,
    /// stderr exceeded the capture ceiling.
    pub stderr_truncated: bool,
    /// Timeout actually enforced, after clamping.
    pub effective_timeout_seconds: i64,
}

/// `VerificationRunOutcome`.
#[derive(Debug, Clone, PartialEq)]
pub struct VerificationRunOutcome {
    /// Verdict of the profile.
    pub status: VerificationStatus,
    /// One entry per command that actually ran, in execution order.
    pub evidence: Vec<VerificationEvidence>,
    /// Why, in Node's words.
    pub reason: String,
    /// Command ids whose logs were truncated at the capture ceiling.
    pub truncated_command_ids: Vec<String>,
    /// Declared prerequisites that could not be machine-checked (non-empty only when blocked).
    pub unverified_prerequisites: Vec<String>,
}

/// `VerificationCommandError` / `VerificationArtifactError`: Node's code and message plus the
/// command the failure belongs to and, for an artifact failure, what the command did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationError {
    /// Code and message, as Node.
    pub error: CompanyError,
    /// `commandId` (the profile id for `verification_profile_invalid`).
    pub command_id: String,
    /// The exit code observed before an artifact write failed.
    pub exit_code: Option<i64>,
    /// The signal observed before an artifact write failed.
    pub signal: Option<String>,
}

impl VerificationError {
    fn command(code: &'static str, command_id: &str, message: impl Into<String>) -> Self {
        Self {
            error: CompanyError::new(code, message),
            command_id: command_id.to_owned(),
            exit_code: None,
            signal: None,
        }
    }
}

impl fmt::Display for VerificationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for VerificationError {}
