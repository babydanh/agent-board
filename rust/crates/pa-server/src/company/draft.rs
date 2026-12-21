//! `contractDraft.ts` (`createContractDraft`) and the two helpers around it Node keeps elsewhere:
//! `normalizeContractProposal` (`companyRuntime.ts:3732-3796`, the shape check at the tool
//! boundary) and `bindDiscoveredProfiles` (`companyCoordinatorRuntime.ts:333-353`).
//!
//! A Director's proposal is model-authored free text. The server owns identity, codes, revision,
//! status and the verification commands; the proposal only names ids (UUIDs it minted), the plan
//! and which discovered profile proves each criterion. One atomic change list comes out, or a
//! refusal with Node's code; nothing is written here.
//!
//! Decision (difference from Node): the candidate is checked by the typed validator of
//! `pa_domain::company::contract`, so a field Node's validator reports by its own code (a scope
//! with no `kind`, say) is refused here when the candidate does not read back as a Contract, as
//! `contract_draft_invalid` with serde's text.
//!
//! Scope: stateless, per call.

use std::collections::{BTreeMap, HashSet};

use pa_domain::company::contract::validate_contract_draft;
use pa_protocol::messages::{CompanyChange, CompanyPrompt, Contract, VerificationProfile};
use serde_json::{Map, Value, json};

use crate::company::coordinator as co;
use crate::company::error::Failure;

fn payload_invalid(message: impl Into<String>) -> Failure {
    Failure::new("company_payload_invalid", message)
}

fn has_string(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).is_some_and(Value::is_string)
}

fn has_list(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).is_some_and(Value::is_array)
}

fn items<'a>(proposal: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    proposal
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// `normalizeContractProposal`: every field the draft normalizer reads is checked here, so the
/// Director hears which field to fix.
///
/// # Errors
/// `company_payload_invalid` with Node's text.
pub fn check_proposal(proposal: &Map<String, Value>) -> Result<(), Failure> {
    let collections = [
        "requirements",
        "phases",
        "tasks",
        "assumptions",
        "decisions",
        "acceptance",
    ];
    let missing: Vec<&str> = collections
        .into_iter()
        .filter(|key| !has_list(proposal, key))
        .collect();
    if !missing.is_empty() {
        return Err(payload_invalid(format!(
            "A Contract proposal needs these collections: {}.",
            missing.join(", ")
        )));
    }
    let mut problems = Vec::new();
    for (index, phase) in items(proposal, "phases").iter().enumerate() {
        let Some(phase) = phase.as_object() else {
            problems.push(format!("phase {index} is not an object"));
            continue;
        };
        for key in ["id", "title"] {
            if !has_string(phase, key) {
                problems.push(format!("phase {index} has no {key}"));
            }
        }
        if !phase.get("ordinal").is_some_and(Value::is_number) {
            problems.push(format!("phase {index} has no ordinal"));
        }
        for key in ["taskIds", "acceptanceIds"] {
            if !has_list(phase, key) {
                problems.push(format!("phase {index} has no {key} list"));
            }
        }
    }
    for (index, task) in items(proposal, "tasks").iter().enumerate() {
        let Some(task) = task.as_object() else {
            problems.push(format!("task {index} is not an object"));
            continue;
        };
        check_task(index, task, &mut problems);
    }
    for (index, criterion) in items(proposal, "acceptance").iter().enumerate() {
        match criterion.as_object() {
            None => problems.push(format!("criterion {index} is not an object")),
            Some(c) if !has_string(c, "id") || !has_list(c, "requirementIds") => problems.push(
                format!("criterion {index} needs an id and a requirementIds list"),
            ),
            Some(_) => {}
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(payload_invalid(format!(
        "The Contract proposal is malformed: {}.",
        problems.join("; ")
    )))
}

fn check_task(index: usize, task: &Map<String, Value>, problems: &mut Vec<String>) {
    for key in [
        "id",
        "phaseId",
        "title",
        "workstreamId",
        "executionMode",
        "routeReason",
    ] {
        if !has_string(task, key) {
            problems.push(format!("task {index} has no {key}"));
        }
    }
    for key in [
        "requirementIds",
        "dependsOn",
        "sharedResources",
        "acceptance",
    ] {
        if !has_list(task, key) {
            problems.push(format!("task {index} has no {key} list"));
        }
    }
    for key in ["readScopes", "writeScopes"] {
        let Some(scopes) = task.get(key).and_then(Value::as_array) else {
            problems.push(format!("task {index} has no {key} list"));
            continue;
        };
        for scope in scopes {
            match scope.as_object() {
                None => problems.push(format!("task {index} has a malformed {key} entry")),
                Some(s) if !has_string(s, "path") || !has_list(s, "operations") => problems.push(
                    format!("task {index} has a {key} entry without a path and operations"),
                ),
                Some(_) => {}
            }
        }
    }
}

/// `bindDiscoveredProfiles`: a criterion is bound to a profile this workspace already discovered
/// (`{criterionId: profileId}` or `{criterionId: {profileId}}`); its commands always come from that
/// profile, so a proposal never introduces a command to run.
#[must_use]
pub fn bind_discovered_profiles(
    discovered: &Map<String, Value>,
    bindings: &Map<String, Value>,
) -> Map<String, Value> {
    let mut bound = Map::new();
    for (criterion, entry) in bindings {
        let profile_id = match entry {
            Value::Object(entry) => entry.get("profileId"),
            other => Some(other),
        };
        let Some(source) = profile_id
            .and_then(Value::as_str)
            .and_then(|id| discovered.get(id))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let mut criterion_ids: Vec<Value> = bound
            .get(criterion)
            .and_then(|p: &Value| p["criterionIds"].as_array().cloned())
            .unwrap_or_default();
        criterion_ids.push(json!(criterion));
        let mut profile = source.clone();
        profile.insert("id".to_owned(), json!(criterion));
        profile.insert("criterionIds".to_owned(), Value::Array(criterion_ids));
        bound.insert(criterion.clone(), Value::Object(profile));
    }
    bound
}

/// `assertDraftShape`.
fn assert_shape(
    proposal: &Map<String, Value>,
    profiles: &Map<String, Value>,
) -> Result<(), Failure> {
    let objects = |key: &str| {
        proposal
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().all(Value::is_object))
    };
    let lists = ["assumptions", "decisions"]
        .iter()
        .all(|k| has_list(proposal, k));
    let records = ["requirements", "phases", "tasks", "acceptance"]
        .iter()
        .all(|k| objects(k));
    if lists && records && profiles.values().all(Value::is_object) {
        return Ok(());
    }
    Err(Failure::new(
        "contract_draft_malformed",
        "The Director returned a malformed Contract draft.",
    ))
}

/// The ids a proposal mints, in Node's order (requirements, phases, tasks, criteria).
fn proposed_ids(proposal: &Map<String, Value>) -> Vec<Option<&str>> {
    ["requirements", "phases", "tasks", "acceptance"]
        .iter()
        .flat_map(|key| items(proposal, key))
        .map(|entry| entry["id"].as_str())
        .collect()
}

/// `/^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i`.
fn is_uuid(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    let lengths = [8, 4, 4, 4, 12];
    if groups.len() != 5
        || groups
            .iter()
            .zip(lengths)
            .any(|(g, n)| g.len() != n || !g.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return false;
    }
    let version = groups[2].as_bytes()[0];
    let variant = groups[3].as_bytes()[0].to_ascii_lowercase();
    (b'1'..=b'8').contains(&version) && matches!(variant, b'8' | b'9' | b'a' | b'b')
}

/// `assertUuidIds`.
fn assert_uuid_ids(proposal: &Map<String, Value>) -> Result<(), Failure> {
    let mut seen = HashSet::new();
    for id in proposed_ids(proposal) {
        let Some(id) = id.filter(|id| is_uuid(id)) else {
            return Err(Failure::new(
                "contract_draft_id_invalid",
                "Every proposed requirement, phase, task, and criterion needs a UUID.",
            ));
        };
        if !seen.insert(id) {
            return Err(Failure::new(
                "contract_draft_id_duplicated",
                format!("The draft reuses entity id {id}."),
            ));
        }
    }
    Ok(())
}

fn ids_of<'a>(contract: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    contract[key]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|entry| entry["id"].as_str())
}

/// `assertUniqueAgainstState`: the draft being revised is replaced whole, so its ids are free.
fn assert_unique(
    state: &Value,
    proposal: &Map<String, Value>,
    replaced: Option<&Value>,
) -> Result<(), Failure> {
    let replaced_id = replaced.and_then(|c| c["id"].as_str());
    let mut used: HashSet<&str> = HashSet::new();
    for contract in state["contracts"]
        .as_object()
        .into_iter()
        .flat_map(Map::values)
    {
        if contract["id"].as_str() == replaced_id {
            continue;
        }
        for key in ["requirements", "phases", "tasks", "acceptance"] {
            used.extend(ids_of(contract, key));
        }
    }
    let replaced_tasks: HashSet<&str> = replaced.map_or_default(|c| ids_of(c, "tasks").collect());
    for task in state["tasks"].as_object().into_iter().flat_map(Map::keys) {
        if !replaced_tasks.contains(task.as_str()) {
            used.insert(task);
        }
    }
    let collision = proposed_ids(proposal)
        .into_iter()
        .flatten()
        .find(|id| used.contains(id));
    match collision {
        Some(id) => Err(Failure::new(
            "contract_draft_id_conflict",
            format!("The draft reuses an existing Company entity id: {id}."),
        )),
        None => Ok(()),
    }
}

/// The listed fields of `value` that are present (Node drops an `undefined` on the way to JSON).
fn pick(value: &Value, keys: &[&str]) -> Map<String, Value> {
    keys.iter()
        .filter_map(|key| value.get(*key).map(|v| ((*key).to_owned(), v.clone())))
        .collect()
}

fn scopes(value: &Value) -> Value {
    match value.as_array() {
        Some(scopes) => scopes
            .iter()
            .map(|s| Value::Object(pick(s, &["path", "kind", "operations"])))
            .collect(),
        None => Value::Null,
    }
}

/// `normalizeTask`.
fn task_of(value: &Value, contract_id: &str, code: &str) -> Value {
    let mut task = pick(
        value,
        &[
            "id",
            "phaseId",
            "title",
            "requirementIds",
            "dependsOn",
            "workstreamId",
            "sharedResources",
            "acceptance",
            "executionMode",
            "routeReason",
        ],
    );
    task.insert("code".to_owned(), json!(code));
    task.insert("contractId".to_owned(), json!(contract_id));
    for key in ["readScopes", "writeScopes"] {
        task.insert(key.to_owned(), scopes(&value[key]));
    }
    task.insert("status".to_owned(), json!("planned"));
    task.insert("attemptIds".to_owned(), json!([]));
    if let Some(files) = value.get("relatedFiles").and_then(Value::as_array) {
        let files: Vec<Value> = files
            .iter()
            .map(|f| Value::Object(pick(f, &["path", "relation", "reason", "artifactId"])))
            .collect();
        task.insert("relatedFiles".to_owned(), Value::Array(files));
    }
    Value::Object(task)
}

/// `normalizeVerificationProfile`.
fn profile_of(value: &Value) -> Value {
    let mut profile = pick(
        value,
        &["id", "criterionIds", "prerequisites", "outputScopes"],
    );
    let commands: Vec<Value> = value["commands"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|c| {
            Value::Object(pick(
                c,
                &["id", "executable", "argv", "cwd", "timeoutSeconds"],
            ))
        })
        .collect();
    profile.insert("commands".to_owned(), Value::Array(commands));
    Value::Object(profile)
}

/// `ensureDraftCanBeRevised`.
fn ensure_revisable(state: &Value, contract: &Value) -> Result<(), Failure> {
    let code = contract["code"].as_str().unwrap_or_default();
    let status = contract["status"].as_str().unwrap_or_default();
    if status != "clarifying" && status != "architecture_review" {
        return Err(Failure::new(
            "contract_revision_closed",
            format!("Contract {code} cannot be revised while it is {status}."),
        ));
    }
    let started = contract["tasks"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|t| {
            t["id"]
                .as_str()
                .and_then(|id| state["tasks"].get(id))
                .unwrap_or(t)
        })
        .any(|t| {
            t["attemptIds"].as_array().is_some_and(|a| !a.is_empty())
                || t.get("sessionId").is_some_and(|s| !s.is_null())
                || t["status"] != "planned"
        });
    if started {
        return Err(Failure::new(
            "contract_revision_has_work",
            format!("Contract {code} has started work and cannot be replaced as a draft."),
        ));
    }
    Ok(())
}

/// What a draft is made from.
pub struct DraftInput<'a> {
    /// The prompt the draft answers.
    pub prompt_id: &'a str,
    /// The Director's proposal (checked by [`check_proposal`]).
    pub proposal: &'a Map<String, Value>,
    /// Bound profiles keyed by criterion id ([`bind_discovered_profiles`]).
    pub verification_profiles: &'a Map<String, Value>,
    /// The id a new Contract takes.
    pub new_contract_id: &'a str,
}

/// `createContractDraft`: the changes of one atomic event, or Node's refusal. `state` is the
/// company state as JSON.
///
/// # Errors
/// `contract_draft_malformed`, `prompt_not_found`, `contract_draft_id_invalid`,
/// `contract_draft_id_duplicated`, `contract_not_found`, `contract_revision_closed`,
/// `contract_revision_has_work`, `contract_draft_id_conflict`, `contract_draft_invalid`.
pub fn create_contract_draft(
    state: &Value,
    input: &DraftInput<'_>,
) -> Result<Vec<CompanyChange>, Failure> {
    let proposal = input.proposal;
    assert_shape(proposal, input.verification_profiles)?;
    let Some(prompt) = state["prompts"].get(input.prompt_id) else {
        return Err(Failure::new(
            "prompt_not_found",
            format!("Unknown prompt: {}", input.prompt_id),
        ));
    };
    assert_uuid_ids(proposal)?;
    let prompt_id = prompt["id"].as_str().unwrap_or(input.prompt_id);
    let existing = match prompt["targetContractId"].as_str() {
        Some(target) => Some(state["contracts"].get(target).ok_or_else(|| {
            Failure::new(
                "contract_not_found",
                format!("Unknown target Contract: {target}"),
            )
        })?),
        None => state["contracts"].as_object().and_then(|contracts| {
            contracts.values().find(|c| {
                c["promptIds"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|id| id == prompt_id))
            })
        }),
    };
    if let Some(existing) = existing {
        ensure_revisable(state, existing)?;
    }
    assert_unique(state, proposal, existing)?;
    let candidate = candidate(state, input, prompt_id, existing);
    validate(prompt, &candidate.contract, &candidate.merged)?;
    changes(state, existing, &candidate)
}

struct Candidate {
    contract: Value,
    tasks: Vec<Value>,
    bound: Map<String, Value>,
    merged: Map<String, Value>,
}

fn candidate(
    state: &Value,
    input: &DraftInput<'_>,
    prompt_id: &str,
    existing: Option<&Value>,
) -> Candidate {
    let proposal = input.proposal;
    let counter = |key: &str| state["counters"][key].as_i64().unwrap_or(0);
    let id = existing
        .and_then(|c| c["id"].as_str())
        .unwrap_or(input.new_contract_id);
    let code = existing.and_then(|c| c["code"].as_str()).map_or_else(
        || format!("PA-C{:04}", counter("contract") + 1),
        str::to_owned,
    );
    let revision = existing.and_then(|c| c["revision"].as_i64()).unwrap_or(0) + 1;
    let tasks: Vec<Value> = items(proposal, "tasks")
        .iter()
        .zip(counter("task") + 1..)
        .map(|(task, n)| task_of(task, id, &format!("PA-T{n:04}")))
        .collect();
    let requirements: Vec<Value> = items(proposal, "requirements")
        .iter()
        .map(|r| {
            Value::Object(pick(
                r,
                &["id", "promptId", "fragmentIds", "text", "kind", "status"],
            ))
        })
        .collect();
    let acceptance: Vec<Value> = items(proposal, "acceptance")
        .iter()
        .map(|c| {
            Value::Object(pick(
                c,
                &["id", "requirementIds", "description", "kind", "required"],
            ))
        })
        .collect();
    // Which tasks sit in a phase, and which criteria they verify, are server-owned: the task ids
    // are minted here, so the membership is derived from each task's own phaseId.
    let phases: Vec<Value> = items(proposal, "phases")
        .iter()
        .map(|phase| derived_phase(phase, &tasks, &acceptance))
        .collect();
    let bound: Map<String, Value> = input
        .verification_profiles
        .iter()
        .map(|(criterion, profile)| (criterion.clone(), profile_of(profile)))
        .collect();
    let mut merged = state["settings"]["verificationProfiles"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    merged.extend(bound.clone());
    let mut prompt_ids: Vec<Value> = existing
        .and_then(|c| c["promptIds"].as_array().cloned())
        .unwrap_or_default();
    if !prompt_ids.iter().any(|p| p == prompt_id) {
        prompt_ids.push(json!(prompt_id));
    }
    let mut contract = json!({
        "id": id, "code": code, "revision": revision, "promptIds": prompt_ids,
        "requirements": requirements, "phases": phases, "tasks": tasks,
        "assumptions": proposal["assumptions"], "decisions": proposal["decisions"],
        "acceptance": acceptance, "status": "architecture_review",
    });
    for key in ["title", "summary", "risks", "relatedFiles"] {
        if let Some(value) = proposal.get(key) {
            contract[key] = value.clone();
        }
    }
    if let Some(reviews) = existing.and_then(|c| c.get("architectureReviews")) {
        contract["architectureReviews"] = reviews.clone();
    }
    Candidate {
        contract,
        tasks,
        bound,
        merged,
    }
}

fn derived_phase(phase: &Value, tasks: &[Value], acceptance: &[Value]) -> Value {
    let mut out = pick(phase, &["id", "title", "ordinal"]);
    let members: Vec<&Value> = tasks
        .iter()
        .filter(|t| t["phaseId"] == phase["id"])
        .collect();
    let mut criteria: Vec<&Value> = Vec::new();
    for id in members
        .iter()
        .flat_map(|t| t["acceptance"].as_array().map_or(&[][..], Vec::as_slice))
    {
        if !criteria.contains(&id) && acceptance.iter().any(|c| &c["id"] == id) {
            criteria.push(id);
        }
    }
    out.insert(
        "taskIds".to_owned(),
        members.iter().map(|t| t["id"].clone()).collect(),
    );
    out.insert(
        "acceptanceIds".to_owned(),
        criteria.into_iter().cloned().collect(),
    );
    Value::Object(out)
}

fn malformed(error: &serde_json::Error) -> Failure {
    Failure::new("contract_draft_invalid", error.to_string())
}

/// `validateContractDraft` on the candidate; `ContractDraftValidationError` joins the messages.
fn validate(prompt: &Value, contract: &Value, merged: &Map<String, Value>) -> Result<(), Failure> {
    let typed: Contract = serde_json::from_value(contract.clone()).map_err(|e| malformed(&e))?;
    let prompt: CompanyPrompt =
        serde_json::from_value(prompt.clone()).map_err(|e| malformed(&e))?;
    let profiles: BTreeMap<String, VerificationProfile> =
        serde_json::from_value(Value::Object(merged.clone())).map_err(|e| malformed(&e))?;
    let validation = validate_contract_draft(&typed, &prompt, &profiles);
    if validation.ok {
        return Ok(());
    }
    let text: Vec<&str> = validation
        .issues
        .iter()
        .map(|i| i.message.as_str())
        .collect();
    Err(Failure::new("contract_draft_invalid", text.join(" ")))
}

fn change(value: Value) -> Result<CompanyChange, Failure> {
    serde_json::from_value(value).map_err(|e| Failure::new("contract_draft_failed", e.to_string()))
}

fn changes(
    state: &Value,
    existing: Option<&Value>,
    candidate: &Candidate,
) -> Result<Vec<CompanyChange>, Failure> {
    let mut out = Vec::new();
    for task in existing.into_iter().flat_map(|c| ids_of(c, "tasks")) {
        out.push(change(
            json!({ "entity": "task", "op": "remove", "id": task }),
        )?);
    }
    let id = candidate.contract["id"].as_str().unwrap_or_default();
    out.push(co::put("contract", id, candidate.contract.clone())?);
    for task in &candidate.tasks {
        out.push(co::put(
            "task",
            task["id"].as_str().unwrap_or_default(),
            task.clone(),
        )?);
    }
    if !candidate.bound.is_empty() {
        let mut settings = state["settings"].clone();
        settings["verificationProfiles"] = Value::Object(candidate.merged.clone());
        out.push(co::put("settings", "settings", settings)?);
    }
    let mut counters = state["counters"].clone();
    let count = |key: &str| counters[key].as_i64().unwrap_or(0);
    let task_count = i64::try_from(candidate.tasks.len()).unwrap_or(i64::MAX);
    let (contracts, tasks) = (
        count("contract") + i64::from(existing.is_none()),
        count("task") + task_count,
    );
    counters["contract"] = json!(contracts);
    counters["task"] = json!(tasks);
    out.push(co::put("counters", "counters", counters)?);
    Ok(out)
}
