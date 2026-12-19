//! `validateVerificationProfile` and the command checks the runner shares with it.

use std::path::Path;

use pa_protocol::messages::{VerificationCommand, VerificationProfile};

use super::{COMPANY_VERIFICATION_DEFAULT_TIMEOUT_SECONDS, COMPANY_VERIFICATION_MAX_COMMANDS};
use crate::company::policy::resolve_workspace_target;
use crate::company::store::FileStore;

/// `VerificationProfileValidation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationProfileValidation {
    /// No issue was found.
    pub valid: bool,
    /// Every issue, in Node's words and order.
    pub issues: Vec<String>,
}

/// `isBlank`: empty after JavaScript's `trim`.
pub(super) fn is_blank(value: &str) -> bool {
    value
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .is_empty()
}

/// `looksLikePath`: a separator or a leading dot makes a path; a bare name is a PATH lookup.
pub(super) fn looks_like_path(executable: &str) -> bool {
    executable.contains('/') || executable.contains('\\') || executable.starts_with('.')
}

/// `path.isAbsolute` (see the module Decision).
pub(super) fn is_absolute(path: &str) -> bool {
    Path::new(path).has_root()
}

/// `resolveTimeoutSeconds`: a non-positive timeout falls back to the default, then the ceiling
/// clamps it.
pub(super) fn resolve_timeout_seconds(command: &VerificationCommand, ceiling_seconds: i64) -> i64 {
    let usable = if command.timeout_seconds > 0 {
        command.timeout_seconds
    } else {
        COMPANY_VERIFICATION_DEFAULT_TIMEOUT_SECONDS
    };
    usable.min(ceiling_seconds)
}

/// `validateCommandShape` (the argv check is the type system's).
pub(super) fn validate_command_shape(command: &VerificationCommand) -> Vec<String> {
    let mut issues = Vec::new();
    if is_blank(&command.id) {
        issues.push("A verification command has no id.".to_owned());
    }
    if is_blank(&command.executable) {
        issues.push(format!("Command {} declares no executable.", command.id));
    }
    issues
}

/// Validate a Contract verification profile without running anything, so a malformed profile is
/// rejected at approval time instead of when somebody waits on a test run.
#[must_use]
pub fn validate_verification_profile(
    fs: &impl FileStore,
    profile: &VerificationProfile,
    workspace_root: &Path,
) -> VerificationProfileValidation {
    let outside = |target: &str| resolve_workspace_target(fs, workspace_root, target).is_none();
    let mut issues = Vec::new();
    let commands = &profile.commands;
    if commands.is_empty() {
        issues.push(format!("Profile {} declares no commands.", profile.id));
    } else if commands.len() > COMPANY_VERIFICATION_MAX_COMMANDS {
        issues.push(format!(
            "Profile {} declares {} commands, above the {COMPANY_VERIFICATION_MAX_COMMANDS} limit.",
            profile.id,
            commands.len()
        ));
    }
    for (index, command) in commands.iter().enumerate() {
        issues.extend(validate_command_shape(command));
        if commands.iter().position(|other| other.id == command.id) != Some(index) {
            issues.push(format!(
                "Profile {} repeats command id {}.",
                profile.id, command.id
            ));
        }
        if is_blank(&command.cwd) || outside(&command.cwd) {
            issues.push(format!(
                "Command {} runs outside the workspace: {}",
                command.id, command.cwd
            ));
        }
        // Only a workspace-relative executable is a boundary problem: a bare name is a PATH
        // lookup and an absolute path is the Contract naming a system toolchain.
        let executable = &command.executable;
        if !is_blank(executable)
            && looks_like_path(executable)
            && !is_absolute(executable)
            && outside(executable)
        {
            issues.push(format!(
                "Command {} resolves outside the workspace: {executable}",
                command.id
            ));
        }
    }
    for scope in &profile.output_scopes {
        if is_blank(scope) || outside(scope) {
            issues.push(format!(
                "Profile {} writes output outside the workspace: {scope}",
                profile.id
            ));
        }
    }
    VerificationProfileValidation {
        valid: issues.is_empty(),
        issues,
    }
}
