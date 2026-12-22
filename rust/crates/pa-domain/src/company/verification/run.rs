//! `runVerificationCommand` / `runVerificationProfile`.

use std::path::PathBuf;

use pa_protocol::messages::{VerificationCommand, VerificationEvidence, VerificationProfile};

use super::validate::{
    is_absolute, looks_like_path, resolve_timeout_seconds, validate_command_shape,
    validate_verification_profile,
};
use super::{
    ApprovedVerificationRun, COMPANY_VERIFICATION_MAX_CAPTURE_BYTES,
    COMPANY_VERIFICATION_MAX_TIMEOUT_SECONDS, COMPANY_VERIFICATION_OUTPUT_MEDIA_TYPE,
    ProcessResult, ProcessSpec, VerificationCommandOutcome, VerificationContext, VerificationError,
    VerificationRunOutcome, VerificationStatus,
};
use crate::company::policy::resolve_workspace_target;

/// What a prerequisite check said.
enum Prerequisite {
    /// No checker is available.
    Uncheckable,
    /// It holds.
    Met,
    /// It does not hold, and why.
    Unmet(String),
}

/// A prerequisite check's answer as JavaScript reads it: an empty reason is falsy, so it holds.
fn check_prerequisite(context: &VerificationContext<'_>, prerequisite: &str) -> Prerequisite {
    let Some(check) = context.check_prerequisite else {
        return Prerequisite::Uncheckable;
    };
    match check(prerequisite) {
        Some(reason) if !reason.is_empty() => Prerequisite::Unmet(reason),
        _ => Prerequisite::Met,
    }
}

/// Shape, cancellation and prerequisites: everything that stops a command before it is resolved.
fn check_before_start(
    run: ApprovedVerificationRun<'_>,
    context: &VerificationContext<'_>,
) -> Result<(), VerificationError> {
    let command = run.command;
    let id = command.id.as_str();
    let shape_issues = validate_command_shape(command);
    if !shape_issues.is_empty() {
        return Err(VerificationError::command(
            "verification_command_invalid",
            id,
            shape_issues.join(" "),
        ));
    }
    if context.process.cancelled() {
        return Err(VerificationError::command(
            "verification_cancelled",
            id,
            format!("Command {id} was cancelled before it started."),
        ));
    }
    for prerequisite in run.prerequisites {
        match check_prerequisite(context, prerequisite) {
            Prerequisite::Uncheckable => {
                return Err(VerificationError::command(
                    "verification_prerequisites_uncheckable",
                    id,
                    format!(
                        "Command {id} declares prerequisite \"{prerequisite}\", but no prerequisite checker is available."
                    ),
                ));
            }
            Prerequisite::Unmet(unmet) => {
                return Err(VerificationError::command(
                    "verification_prerequisite_unmet",
                    id,
                    format!("Command {id} is blocked by prerequisite \"{prerequisite}\": {unmet}"),
                ));
            }
            Prerequisite::Met => {}
        }
    }
    Ok(())
}

/// `resolveCommandCwd` + `resolveExecutable`: real paths inside the workspace, or a refusal.
fn resolve_targets(
    command: &VerificationCommand,
    context: &VerificationContext<'_>,
) -> Result<(PathBuf, String), VerificationError> {
    let id = command.id.as_str();
    let Some(cwd) = resolve_workspace_target(&context.fs, context.workspace_root, &command.cwd)
    else {
        return Err(VerificationError::command(
            "verification_cwd_outside_workspace",
            id,
            format!(
                "Verification command {id} runs outside the workspace: {}",
                command.cwd
            ),
        ));
    };
    let executable = &command.executable;
    if !looks_like_path(executable) || is_absolute(executable) {
        return Ok((cwd, executable.clone()));
    }
    let Some(resolved) = resolve_workspace_target(&context.fs, context.workspace_root, executable)
    else {
        return Err(VerificationError::command(
            "verification_executable_outside_workspace",
            id,
            format!("Verification command {id} resolves outside the workspace: {executable}"),
        ));
    };
    Ok((cwd, resolved.to_string_lossy().into_owned()))
}

/// `describeFailure`.
fn describe_failure(command_id: &str, result: &ProcessResult) -> String {
    let label = format!("Command {command_id}");
    if let Some(spawn_error) = &result.spawn_error {
        return format!("{label} could not be started ({spawn_error}).");
    }
    if result.aborted {
        return format!("{label} was cancelled before it finished.");
    }
    if result.timed_out {
        return format!(
            "{label} produced no exit code: it exceeded its timeout and was killed, which is a failure, never a pass."
        );
    }
    if let Some(signal) = result.signal.as_deref().filter(|signal| !signal.is_empty()) {
        return format!("{label} was terminated by signal {signal}; a signal is not a pass.");
    }
    format!("{label} exited {} instead of 0.", js_exit(result.exit_code))
}

/// `String(exitCode)`.
fn js_exit(exit_code: Option<i64>) -> String {
    exit_code.map_or_else(|| "undefined".to_owned(), |code| code.to_string())
}

/// Both streams are always stored, so "no output" and "output not captured" never look alike;
/// the first failed write stops, and the observed exit code travels on the error.
fn store_logs(
    command_id: &str,
    result: &ProcessResult,
    context: &mut VerificationContext<'_>,
) -> Result<(String, String), VerificationError> {
    let failed = || VerificationError {
        exit_code: result.exit_code,
        signal: result.signal.clone(),
        ..VerificationError::command(
            "verification_artifact_write_failed",
            command_id,
            format!(
                "Command {command_id} finished (exit {}) but its output could not be stored, so no evidence was recorded.",
                js_exit(result.exit_code)
            ),
        )
    };
    let stdout = context
        .store
        .write_artifact(
            result.stdout.bytes(),
            COMPANY_VERIFICATION_OUTPUT_MEDIA_TYPE,
        )
        .map_err(|_| failed())?;
    let stderr = context
        .store
        .write_artifact(
            result.stderr.bytes(),
            COMPANY_VERIFICATION_OUTPUT_MEDIA_TYPE,
        )
        .map_err(|_| failed())?;
    Ok((stdout, stderr))
}

/// Run one approved command to completion and return its evidence. The command starts only after
/// its cwd and executable are proven to be inside the workspace, and the evidence exists only
/// after both output artifacts are persisted.
///
/// # Errors
/// `verification_command_invalid`, `verification_cancelled`,
/// `verification_prerequisites_uncheckable`, `verification_prerequisite_unmet`,
/// `verification_cwd_outside_workspace`, `verification_executable_outside_workspace` (nothing
/// started), `verification_spawn_failed`, `verification_artifact_write_failed`.
pub fn run_verification_command(
    run: ApprovedVerificationRun<'_>,
    context: &mut VerificationContext<'_>,
) -> Result<VerificationCommandOutcome, VerificationError> {
    let command = run.command;
    let ceiling_seconds = context
        .max_timeout_seconds
        .unwrap_or(COMPANY_VERIFICATION_MAX_TIMEOUT_SECONDS)
        .max(1);
    let capture_limit = context
        .max_capture_bytes
        .unwrap_or(COMPANY_VERIFICATION_MAX_CAPTURE_BYTES)
        .max(1024);
    check_before_start(run, context)?;
    let (cwd, executable) = resolve_targets(command, context)?;
    let effective_timeout_seconds = resolve_timeout_seconds(command, ceiling_seconds);
    let spec = ProcessSpec {
        executable,
        argv: command.argv.clone(),
        cwd,
        timeout_ms: effective_timeout_seconds
            .unsigned_abs()
            .saturating_mul(1000),
        capture_limit,
    };
    let result = context.process.run(&spec).map_err(|message| {
        VerificationError::command(
            "verification_spawn_failed",
            &spec.executable,
            format!("Could not start {}: {message}", spec.executable),
        )
    })?;
    let clean = !result.timed_out && !result.aborted && result.spawn_error.is_none();
    let passed = clean && result.exit_code == Some(0);
    let (stdout_artifact_id, stderr_artifact_id) = store_logs(&command.id, &result, context)?;
    let evidence = VerificationEvidence {
        id: context.ids.next_id(),
        command: command.clone(),
        started_at: result.started_at.clone(),
        ended_at: result.ended_at.clone(),
        exit_code: result.exit_code,
        signal: result.signal.clone().filter(|signal| !signal.is_empty()),
        stdout_artifact_id: Some(stdout_artifact_id),
        stderr_artifact_id: Some(stderr_artifact_id),
        prerequisites: (!run.prerequisites.is_empty()).then(|| run.prerequisites.to_vec()),
        criterion_ids: run.criterion_ids.to_vec(),
    };
    let status = if passed {
        VerificationStatus::Passed
    } else if result.spawn_error.is_some() {
        VerificationStatus::Blocked
    } else {
        VerificationStatus::Failed
    };
    Ok(VerificationCommandOutcome {
        status,
        evidence,
        reason: if passed {
            "Command exited 0.".to_owned()
        } else {
            describe_failure(&command.id, &result)
        },
        stdout_truncated: result.stdout.dropped() > 0,
        stderr_truncated: result.stderr.dropped() > 0,
        effective_timeout_seconds,
    })
}

fn blocked(reason: String, unverified_prerequisites: Vec<String>) -> VerificationRunOutcome {
    VerificationRunOutcome {
        status: VerificationStatus::Blocked,
        evidence: Vec::new(),
        reason,
        truncated_command_ids: Vec::new(),
        unverified_prerequisites,
    }
}

/// The profile's prerequisites: a blocked outcome when one cannot be checked or is unmet. A
/// prerequisite nobody can check is not one nobody needs: running anyway would turn a broken
/// machine into a red log that reads like a code defect.
fn check_profile_prerequisites(
    profile: &VerificationProfile,
    context: &VerificationContext<'_>,
) -> Option<VerificationRunOutcome> {
    let mut unverified = Vec::new();
    let mut unmet = Vec::new();
    for prerequisite in &profile.prerequisites {
        match check_prerequisite(context, prerequisite) {
            Prerequisite::Uncheckable => unverified.push(prerequisite.clone()),
            Prerequisite::Unmet(reason) => unmet.push(format!("{prerequisite} ({reason})")),
            Prerequisite::Met => {}
        }
    }
    if !unverified.is_empty() {
        return Some(blocked(
            format!(
                "These declared prerequisites could not be checked because no prerequisite checker is available: {}. No command was started.",
                unverified.join("; ")
            ),
            unverified,
        ));
    }
    if !unmet.is_empty() {
        return Some(blocked(
            format!(
                "Unmet prerequisites: {}. No command was started.",
                unmet.join("; ")
            ),
            unverified,
        ));
    }
    None
}

/// Run an approved profile's commands in declaration order. Sequential: with `stop_on_failure`
/// (Node's default) a suite does not run after its build failed. An unmet or uncheckable
/// prerequisite blocks before anything starts.
///
/// # Errors
/// `verification_profile_invalid` (with the profile id as `command_id`), and any error of
/// [`run_verification_command`].
pub fn run_verification_profile(
    profile: &VerificationProfile,
    context: &mut VerificationContext<'_>,
    stop_on_failure: bool,
) -> Result<VerificationRunOutcome, VerificationError> {
    let validation = validate_verification_profile(&context.fs, profile, context.workspace_root);
    if !validation.valid {
        return Err(VerificationError::command(
            "verification_profile_invalid",
            &profile.id,
            validation.issues.join(" "),
        ));
    }
    if let Some(outcome) = check_profile_prerequisites(profile, context) {
        return Ok(outcome);
    }
    let mut evidence = Vec::new();
    let mut truncated_command_ids = Vec::new();
    let mut failures = Vec::new();
    for command in &profile.commands {
        let run = ApprovedVerificationRun {
            command,
            criterion_ids: &profile.criterion_ids,
            prerequisites: &profile.prerequisites,
        };
        let outcome = run_verification_command(run, context)?;
        evidence.push(outcome.evidence);
        if outcome.stdout_truncated || outcome.stderr_truncated {
            truncated_command_ids.push(command.id.clone());
        }
        if outcome.status != VerificationStatus::Passed {
            failures.push(outcome.reason);
            if stop_on_failure {
                break;
            }
        }
    }
    let (status, reason) = if failures.is_empty() {
        (
            VerificationStatus::Passed,
            format!("All {} verification command(s) exited 0.", evidence.len()),
        )
    } else {
        (VerificationStatus::Failed, failures.join(" "))
    };
    Ok(VerificationRunOutcome {
        status,
        evidence,
        reason,
        truncated_command_ids,
        unverified_prerequisites: Vec::new(),
    })
}
