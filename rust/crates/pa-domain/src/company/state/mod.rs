//! Company state: the durable domain reducer, ported from `server/src/company/companyState.ts`
//! (task 3.9, port-only, design §12b.2 P). A pure value built from the initial state plus the
//! ordered event journal; no IO, no runtime, no global env.
//!
//! Scope: per folder. One `CompanyState` belongs to one company namespace
//! (`company/<sha256(workspace key)>/`); nothing here is per Node generation or per socket.
//!
//! Parity notes (Decision): entity maps are `BTreeMap`, so iteration is by key, where Node
//! iterates in insertion order; no ported logic iterates a map without sorting it itself. An
//! insertion-ordered map was not taken: the nested `roleProfiles` / `verificationProfiles` are
//! generated `pa-protocol` types (`BTreeMap`, from asyncapi) and would stay sorted anyway, and
//! `indexmap` is not a workspace dependency. So a `state.json` Rust wrote lists each entity
//! map (and the role profiles) by id, and struct fields in schema order; numbers are written
//! as Node writes them. Effect on Node after a rollback: `JSON.parse` keeps that order, so
//! until Node rewrites the snapshot the unsorted `Object.values(state.*)` reads
//! (`companyCoordinatorRuntime.ts` snapshot lists of contracts, tasks, questions, attempts,
//! evidence, reports, quotas, usage; first-match `find` over sessions, which match unique ids)
//! see id order instead of creation order, so a list the board shows without sorting it can
//! change order; no value changes. Ids Node adds afterwards come after the loaded ones.
//! Node's `company_invalid_change` cannot happen here: [`CompanyChange`] is a closed enum.
//!
//! Node cases ported:
//! - `companyState.test.ts` "starts with the approved resource bounds and monotonic counters"
//! - `companyState.test.ts` "applies an event only at its base revision and advances the durable sequence"
//! - `companyStore.ts` `withMissingRoleProfiles` (a board saved before the chat role gains its profile)
//! - `hostModelRoles.ts` `resolveCompanyModelRoles` / `parseHostModelRolesPayload` (pure half)

mod error;
mod model_roles;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use pa_protocol::ConstInt;
use pa_protocol::messages::{
    Attempt, CompanyChange, CompanyCounters, CompanyPrompt, CompanyRemoveChangeEntity,
    CompanyReport, CompanyRole, CompanySession, CompanySettings, Contract, Question, QuotaSnapshot,
    RoleProfile, RoleProfileToolsPolicy, Task, UsageRecord, VerificationEvidence,
};
use serde::{Deserialize, Serialize};

pub use error::CompanyError;
pub use model_roles::{
    COMPANY_HOST_DEFAULT_ROLE, COMPANY_ROLES, CompanyModelResolution, CompanyRoleModelAssignment,
    HostRoleSelector, ModelSource, default_model, fallback_thinking, host_role_for,
    parse_host_model_roles_payload, resolve_company_model_roles, role_name,
};

/// `COMPANY_SCHEMA_VERSION`.
pub const COMPANY_SCHEMA_VERSION: i64 = 1;

/// The durable company state of one folder (`CompanyState` in `core/asyncapi.yaml`).
///
/// Unknown top-level keys are ignored on read (Node reads `state.json` with a bare
/// `JSON.parse`); entity values keep the schema's strict shapes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanyState {
    /// Always 1.
    pub schema_version: ConstInt<1>,
    /// Sequence of the last applied event.
    pub revision: i64,
    /// Display-code counters.
    pub counters: CompanyCounters,
    /// Folder settings.
    pub settings: CompanySettings,
    /// Prompts by id.
    pub prompts: BTreeMap<String, CompanyPrompt>,
    /// Contracts by id.
    pub contracts: BTreeMap<String, Contract>,
    /// Tasks by id.
    pub tasks: BTreeMap<String, Task>,
    /// Sessions by id.
    pub sessions: BTreeMap<String, CompanySession>,
    /// Questions by id.
    pub questions: BTreeMap<String, Question>,
    /// Attempts by id.
    pub attempts: BTreeMap<String, Attempt>,
    /// Reports by id.
    pub reports: BTreeMap<String, CompanyReport>,
    /// Verification evidence by id.
    pub evidence: BTreeMap<String, VerificationEvidence>,
    /// Usage records per company session, in event order.
    pub usage_index: BTreeMap<String, Vec<UsageRecord>>,
    /// Quota snapshots by id.
    pub quotas: BTreeMap<String, QuotaSnapshot>,
}

/// One committed journal record (`CompanyEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanyEvent {
    /// Event id (UUID).
    pub id: String,
    /// Revision this event produces.
    pub sequence: i64,
    /// ISO timestamp.
    pub at: String,
    /// Revision the event was built on.
    pub base_revision: i64,
    /// Changes, applied in order.
    pub changes: Vec<CompanyChange>,
}

fn tools_policy(role: CompanyRole) -> RoleProfileToolsPolicy {
    match role {
        CompanyRole::Director | CompanyRole::Advisor | CompanyRole::Judge => {
            RoleProfileToolsPolicy::ReadOnly
        }
        CompanyRole::Worker => RoleProfileToolsPolicy::ScopedWrite,
        CompanyRole::Qa => RoleProfileToolsPolicy::VerificationOnly,
        CompanyRole::Chat => RoleProfileToolsPolicy::Omp,
    }
}

/// `createRoleProfiles`: one profile per role on the model the resolution gave it.
#[must_use]
pub fn create_role_profiles(model_roles: &CompanyModelResolution) -> BTreeMap<String, RoleProfile> {
    model_roles
        .assignments
        .iter()
        .map(|assignment| {
            let profile = RoleProfile {
                role: assignment.role,
                requested_model: assignment.model.clone(),
                thinking: assignment.thinking.clone(),
                // An empty fingerprint means "no company workflow loaded" (Node comment).
                workflow_fingerprint: String::new(),
                tools_policy: tools_policy(assignment.role),
            };
            (role_name(assignment.role).to_owned(), profile)
        })
        .collect()
}

/// `createInitialCompanySettings`.
#[must_use]
pub fn create_initial_company_settings(
    workspace_path: &str,
    model_roles: &CompanyModelResolution,
) -> CompanySettings {
    CompanySettings {
        workspace_path: workspace_path.to_owned(),
        max_retained_sessions: ConstInt,
        max_live_runners: ConstInt,
        max_concurrent_model_calls: ConstInt,
        max_workers: ConstInt,
        idle_park_seconds: ConstInt,
        role_profiles: create_role_profiles(model_roles),
        verification_profiles: BTreeMap::new(),
    }
}

fn fallback_or(
    model_roles: Option<&CompanyModelResolution>,
) -> std::borrow::Cow<'_, CompanyModelResolution> {
    model_roles.map_or_else(
        || std::borrow::Cow::Owned(resolve_company_model_roles(None)),
        std::borrow::Cow::Borrowed,
    )
}

/// `createInitialCompanyState`; `None` resolves the documented fallback models.
#[must_use]
pub fn create_initial_company_state(
    workspace_path: &str,
    model_roles: Option<&CompanyModelResolution>,
) -> CompanyState {
    CompanyState {
        schema_version: ConstInt,
        revision: 0,
        counters: CompanyCounters {
            session: 0,
            task: 0,
            contract: 0,
        },
        settings: create_initial_company_settings(workspace_path, &fallback_or(model_roles)),
        prompts: BTreeMap::new(),
        contracts: BTreeMap::new(),
        tasks: BTreeMap::new(),
        sessions: BTreeMap::new(),
        questions: BTreeMap::new(),
        attempts: BTreeMap::new(),
        reports: BTreeMap::new(),
        evidence: BTreeMap::new(),
        usage_index: BTreeMap::new(),
        quotas: BTreeMap::new(),
    }
}

/// `withMissingRoleProfiles`: adds the profile of each role the stored settings predate; every
/// stored profile stays as it was.
#[must_use]
pub fn with_missing_role_profiles(
    mut state: CompanyState,
    model_roles: Option<&CompanyModelResolution>,
) -> CompanyState {
    let profiles = &mut state.settings.role_profiles;
    if COMPANY_ROLES
        .iter()
        .all(|&role| profiles.contains_key(role_name(role)))
    {
        return state;
    }
    for (name, profile) in create_role_profiles(&fallback_or(model_roles)) {
        profiles.entry(name).or_insert(profile);
    }
    state
}

/// `applyCompanyEvent`: a new state, the input untouched.
///
/// # Errors
/// `company_revision_conflict` when `baseRevision` is not the current revision,
/// `company_sequence_conflict` when `sequence` does not follow it.
pub fn apply_company_event(
    state: &CompanyState,
    event: &CompanyEvent,
) -> Result<CompanyState, CompanyError> {
    if event.base_revision != state.revision {
        return Err(CompanyError::new(
            "company_revision_conflict",
            format!(
                "Event base revision {} does not match current revision {}.",
                event.base_revision, state.revision
            ),
        ));
    }
    if event.sequence != state.revision + 1 {
        return Err(CompanyError::new(
            "company_sequence_conflict",
            format!(
                "Event sequence {} does not follow revision {}.",
                event.sequence, state.revision
            ),
        ));
    }
    let mut next = state.clone();
    next.revision = event.sequence;
    for change in &event.changes {
        apply_change(&mut next, change.clone());
    }
    Ok(next)
}

fn apply_remove(state: &mut CompanyState, entity: CompanyRemoveChangeEntity, id: &str) {
    match entity {
        CompanyRemoveChangeEntity::Prompt => drop(state.prompts.remove(id)),
        CompanyRemoveChangeEntity::Contract => drop(state.contracts.remove(id)),
        CompanyRemoveChangeEntity::Task => drop(state.tasks.remove(id)),
        CompanyRemoveChangeEntity::Session => drop(state.sessions.remove(id)),
        CompanyRemoveChangeEntity::Question => drop(state.questions.remove(id)),
        CompanyRemoveChangeEntity::Attempt => drop(state.attempts.remove(id)),
        CompanyRemoveChangeEntity::Report => drop(state.reports.remove(id)),
        CompanyRemoveChangeEntity::Evidence => drop(state.evidence.remove(id)),
        CompanyRemoveChangeEntity::Usage => drop(state.usage_index.remove(id)),
        CompanyRemoveChangeEntity::Quota => drop(state.quotas.remove(id)),
    }
}

fn apply_change(state: &mut CompanyState, change: CompanyChange) {
    match change {
        CompanyChange::CompanyRemoveChange(c) => apply_remove(state, c.entity, &c.id),
        CompanyChange::CompanyPromptPutChange(c) => drop(state.prompts.insert(c.id, c.value)),
        CompanyChange::CompanyContractPutChange(c) => drop(state.contracts.insert(c.id, c.value)),
        CompanyChange::CompanyTaskPutChange(c) => drop(state.tasks.insert(c.id, c.value)),
        CompanyChange::CompanySessionPutChange(c) => drop(state.sessions.insert(c.id, c.value)),
        CompanyChange::CompanyQuestionPutChange(c) => drop(state.questions.insert(c.id, c.value)),
        CompanyChange::CompanyAttemptPutChange(c) => drop(state.attempts.insert(c.id, c.value)),
        CompanyChange::CompanyReportPutChange(c) => drop(state.reports.insert(c.id, c.value)),
        CompanyChange::CompanyEvidencePutChange(c) => drop(state.evidence.insert(c.id, c.value)),
        CompanyChange::CompanySettingsPutChange(c) => state.settings = c.value,
        // One bucket per company session, appended in event order (deduped downstream).
        CompanyChange::CompanyUsagePutChange(c) => {
            state.usage_index.entry(c.id).or_default().push(c.value);
        }
        CompanyChange::CompanyQuotaPutChange(c) => drop(state.quotas.insert(c.id, c.value)),
        CompanyChange::CompanyCountersPutChange(c) => state.counters = c.value,
    }
}
