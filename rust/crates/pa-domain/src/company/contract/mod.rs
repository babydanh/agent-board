//! The contract validator, ported from `server/src/company/contractValidator.ts` together with
//! the graph rules it merges from `server/src/company/companyWorkflow.ts` (`validateContract`,
//! `detectDependencyCycles`) (task 3.9, port-only, design §12b.2 P).
//!
//! It answers "may this Contract be put in front of the user?": the proposed record, the stored
//! prompt it answers and the configured verification profiles are checked against each other, and
//! every disagreement provable from those three values is reported. Pure and total: no IO, no
//! clock, no mutation of its arguments. Realpath, symlink and junction escapes are the
//! coordinator's check before dispatch; the path checks here are lexical.
//!
//! Scope: per call. One call validates one Contract against one prompt and returns a value;
//! nothing is kept between calls, nothing is per folder, per Node generation or per socket.
//!
//! Decisions (differences from Node):
//! - The wire structs of `pa_protocol::messages` are typed, so serde refuses on the way in what
//!   Node checks by hand. These codes are never produced here: `criterion_kind_invalid`,
//!   `write_scope_kind_invalid` / `read_scope_kind_invalid`, `write_scope_operation_invalid` /
//!   `read_scope_operation_invalid`, `write_scope_scopes_invalid` / `read_scope_scopes_invalid`,
//!   and `verification_command_argv_invalid` / `verification_command_timeout_invalid` /
//!   `phase_ordinal_invalid` for a non-list, non-string or fractional value (their
//!   empty-argument, out-of-range and negative halves are checked). A `required` flag is a
//!   `bool`, so "required unless explicitly false" is simply `required`.
//! - Verification profiles are a `BTreeMap`, so they are visited in key order where Node visits
//!   `Object.entries` in insertion order; only the order of the reported issues can differ.
//! - Node counts the profiles claiming a criterion by object identity, which its own doc calls
//!   "per profile VALUE"; here they are counted by value equality, so one profile stored under
//!   several keys (separate objects once read back from JSON) still resolves to one.
//! - `contractDraft.ts` (it calls this validator) and `contractWorkflow.ts` (the architecture
//!   review loop) are consumers, not dependencies, and are not ported here; neither are the
//!   scheduler (`selectReadyTasks`, `writeScopesOverlap`) of `companyWorkflow.ts`.
//!
//! Node cases ported:
//! - `companyContractValidator.test.ts`: "accepts a draft whose contract, prompt and verification
//!   profile agree", "leaves the contract, prompt and profiles untouched", "reports the base graph
//!   rules it does not restate", "rejects a fragment no requirement classifies", "rejects a
//!   requirement that classifies nothing", "rejects a fragment two requirements claim", "rejects a
//!   requirement that repeats one fragment", "rejects a requirement pointing at a fragment of
//!   another prompt", "rejects a requirement that belongs to another prompt", "rejects a contract
//!   that does not link the prompt it answers", "rejects a contract that lists the same prompt
//!   twice", "rejects a prompt that was split into no fragments", "rejects a duplicated requirement
//!   id", "rejects a requirement with no text", "rejects a task that serves an unknown
//!   requirement", "rejects a task that serves no requirement at all", "rejects an acceptance
//!   criterion that serves an unknown requirement", "rejects an acceptance criterion with no
//!   description", "rejects a task that belongs to another contract", "rejects a task in an
//!   unknown phase", "rejects a phase listing a task that is not in the contract", "rejects a task
//!   no phase lists", "rejects a task two phases claim", "rejects a phase listing a task that
//!   declares another phase", "rejects a duplicated task id", "rejects duplicate phase ordinals",
//!   "rejects a phase ordinal that is not a whole number" (as a negative ordinal), "rejects phases
//!   listed out of order", "rejects a duplicated phase id", "rejects an acceptance criterion no
//!   phase lists", "rejects a phase listing the same acceptance criterion twice", "rejects a phase
//!   listing an acceptance criterion the contract does not define", "rejects a task verifying an
//!   unknown acceptance criterion", "rejects a task that verifies a criterion owned by another
//!   phase", "rejects a required command criterion with no configured profile", "refuses a
//!   required review or surface criterion, which no evidence can ever pass", "accepts an optional
//!   review criterion as a note beside a required command", "refuses a task held only to optional
//!   criteria, which would pass with no evidence", "does not ask an optional command criterion for
//!   a profile", "rejects a profile that runs no command", "rejects a profile keyed by a criterion
//!   it does not claim", "rejects two profiles claiming the same required criterion", "accepts one
//!   profile keyed to several criteria", "rejects a profile claiming a criterion the company never
//!   keyed", "accepts a profile shared with criteria another contract keyed", "ignores
//!   verification profiles that belong to another contract", "accepts the workspace root as a
//!   command working directory", "rejects a verification command with …" (the 11 representable
//!   cases of `COMMAND_CASES`), "rejects two commands of one profile sharing an id", "rejects a
//!   write scope with …" (all 8 `WRITE_PATH_CASES`), "rejects a read scope with …" (all 3
//!   `READ_PATH_CASES`), "rejects a scope that declares no operations", "rejects a scope that
//!   repeats one operation", "rejects the same scope declared twice on one task". The
//!   unrepresentable cases ("requires a profile when required is not explicitly false", "rejects a
//!   required command criterion whose kind is not one it knows", "rejects a write scope that
//!   declares a read operation", "rejects a read scope that declares a write operation", "rejects
//!   an unknown scope kind", argv-not-a-list, fractional and infinite timeouts) are covered by one
//!   test proving serde refuses them.
//! - `companyWorkflow.test.ts`: "rejects a dependency cycle instead of scheduling it", "reports a
//!   task whose dependency is not in the contract", "rejects a task whose acceptance is empty and a
//!   criterion with no requirement", "accepts a contract whose tasks form a DAG with covered
//!   criteria".

mod checks;
mod graph;
mod paths;
mod plan;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};

use pa_protocol::messages::{CompanyPrompt, Contract, VerificationProfile};
use serde::Serialize;

pub use graph::{detect_dependency_cycles, validate_contract};

/// One reason a Contract is refused (`ContractIssue` of `companyWorkflow.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractIssue {
    /// Stable machine code, identical to Node's.
    pub code: String,
    /// Human-readable text, Node's wording.
    pub message: String,
    /// Display code of the task the issue is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_code: Option<String>,
    /// Requirement the issue is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement_id: Option<String>,
    /// Acceptance criterion the issue is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub criterion_id: Option<String>,
}

impl ContractIssue {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            task_code: None,
            requirement_id: None,
            criterion_id: None,
        }
    }

    fn task(mut self, code: &str) -> Self {
        self.task_code = Some(code.to_owned());
        self
    }

    fn requirement(mut self, id: &str) -> Self {
        self.requirement_id = Some(id.to_owned());
        self
    }

    fn criterion(mut self, id: &str) -> Self {
        self.criterion_id = Some(id.to_owned());
        self
    }
}

/// Every reason a Contract is refused; `ok` exactly when there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContractValidation {
    /// No issue was found.
    pub ok: bool,
    /// The issues, in the order Node reports them (see the module Decisions).
    pub issues: Vec<ContractIssue>,
}

impl ContractValidation {
    fn from_issues(issues: Vec<ContractIssue>) -> Self {
        Self {
            ok: issues.is_empty(),
            issues,
        }
    }
}

/// `validateContractDraft`: check a proposed Contract against the prompt it answers and the
/// verification profiles the company has configured (keyed by acceptance criterion id, as
/// `CompanySettings.verificationProfiles`), then merge the graph rules of [`validate_contract`].
#[must_use]
pub fn validate_contract_draft(
    contract: &Contract,
    prompt: &CompanyPrompt,
    verification_profiles: &BTreeMap<String, VerificationProfile>,
) -> ContractValidation {
    let mut issues = Vec::new();
    let requirement_ids: HashSet<&str> = contract
        .requirements
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    checks::validate_prompt_link(contract, prompt, &mut issues);
    checks::validate_requirements(contract, prompt, &mut issues);
    let criteria = checks::validate_criteria(contract, &requirement_ids, &mut issues);
    checks::validate_verification(contract, &criteria, verification_profiles, &mut issues);
    plan::validate_phases_and_tasks(contract, &requirement_ids, &criteria, &mut issues);
    plan::validate_task_scopes(contract, &mut issues);
    issues.extend(validate_contract(contract).issues);
    ContractValidation::from_issues(issues)
}
