//! The verification gate and the repair bound (`evaluateVerification`, `nextAttemptOutcome` of
//! `companyWorkflow.ts`).

use std::collections::{BTreeMap, HashSet};

use pa_protocol::messages::{AcceptanceCriterion, TaskStatus, VerificationEvidence};

/// Automatic repair cycles allowed after the first attempt.
pub const MAX_AUTOMATIC_REPAIR_CYCLES: usize = 2;

const PASSED: &str = "Verification command exited 0.";
const NO_EVIDENCE: &str = "No verification evidence was recorded for this criterion.";
const NO_EXIT_CODE: &str =
    "Verification produced no exit code (timeout or kill); that is a failure, never a pass.";
const NOT_ZERO: &str = "Verification command did not exit 0.";

/// The verdict on one acceptance criterion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionVerdict {
    /// Criterion id.
    pub id: String,
    /// Some command mapped to it exited 0.
    pub passed: bool,
    /// The passing evidence, or every matching run when none passed.
    pub evidence_ids: Vec<String>,
    /// Why, in Node's words.
    pub reason: String,
}

/// Pass/fail decided from evidence alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationVerdict {
    /// Every required criterion passed, and there was at least one.
    pub passed: bool,
    /// One verdict per criterion, in criterion order.
    pub criteria: Vec<CriterionVerdict>,
    /// `<criterion id>: <reason>` for every failed required criterion.
    pub issues: Vec<String>,
}

/// How a failed attempt is handled (`nextAttemptOutcome`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepairDecision {
    /// `ChangesRequested` while repairs remain, then `Failed`.
    pub status: TaskStatus,
    /// Repair cycles spent.
    pub repair_cycles: usize,
}

/// `evaluateVerification`: a criterion passes only when some command mapped to it exited 0; a
/// missing exit code (timeout, kill) is a failure. Optional criteria are reported but never block.
#[must_use]
pub fn evaluate_verification(
    criteria: &[&AcceptanceCriterion],
    commands_by_criterion: &BTreeMap<String, Vec<String>>,
    evidence: &[&VerificationEvidence],
) -> VerificationVerdict {
    let mut verdicts = Vec::new();
    let mut issues = Vec::new();
    for criterion in criteria {
        let command_ids: HashSet<&str> = commands_by_criterion
            .get(&criterion.id)
            .map_or_else(HashSet::new, |ids| ids.iter().map(String::as_str).collect());
        let matching: Vec<&VerificationEvidence> = evidence
            .iter()
            .copied()
            .filter(|entry| command_ids.contains(entry.command.id.as_str()))
            .collect();
        let passing: Vec<String> = matching
            .iter()
            .filter(|entry| entry.exit_code == Some(0))
            .map(|entry| entry.id.clone())
            .collect();
        if !passing.is_empty() {
            verdicts.push(CriterionVerdict {
                id: criterion.id.clone(),
                passed: true,
                evidence_ids: passing,
                reason: PASSED.to_owned(),
            });
            continue;
        }
        let reason = if matching.is_empty() {
            NO_EVIDENCE
        } else if matching.iter().any(|entry| entry.exit_code.is_none()) {
            NO_EXIT_CODE
        } else {
            NOT_ZERO
        };
        verdicts.push(CriterionVerdict {
            id: criterion.id.clone(),
            passed: false,
            evidence_ids: matching.iter().map(|entry| entry.id.clone()).collect(),
            reason: reason.to_owned(),
        });
        if criterion.required {
            issues.push(format!("{}: {reason}", criterion.id));
        }
    }
    let required: Vec<&CriterionVerdict> = verdicts
        .iter()
        .filter(|verdict| criteria.iter().any(|c| c.id == verdict.id && c.required))
        .collect();
    VerificationVerdict {
        // With no required criterion, "all passed" would be vacuous: done must be proven.
        passed: !required.is_empty() && required.iter().all(|verdict| verdict.passed),
        criteria: verdicts,
        issues,
    }
}

/// `nextAttemptOutcome`: attempt 1 failing earns the first repair, attempt 2 the second; a third
/// failure is terminal.
#[must_use]
pub fn next_attempt_outcome(attempts_so_far: usize) -> RepairDecision {
    if attempts_so_far > MAX_AUTOMATIC_REPAIR_CYCLES {
        return RepairDecision {
            status: TaskStatus::Failed,
            repair_cycles: MAX_AUTOMATIC_REPAIR_CYCLES,
        };
    }
    RepairDecision {
        status: TaskStatus::ChangesRequested,
        repair_cycles: attempts_so_far,
    }
}
