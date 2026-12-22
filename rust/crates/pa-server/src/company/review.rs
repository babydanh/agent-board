//! The company tools of the review chain (`companyRuntime.ts` 2903-3420 with the coordinator
//! commands of `companyCoordinatorRuntime.ts` they call): a Director's Contract draft goes to the
//! Advisor; the reviewers are dispatched as Node's `dispatchReviewer` does.
//!
//! Locking: each coordinator command holds the folder queue for its checks and its one commit; a
//! reviewer dispatch runs after it, taking the queue only per commit (a run start never holds the
//! folder's other commands).
//!
//! Scope: stateless; per open folder through [`Folder`].

use std::sync::Arc;

use pa_domain::company::engine::IdSource as _;
use pa_protocol::messages::CompanySession;
use serde_json::{Map, Value, json};

use crate::company::chat::acquire_role;
use crate::company::coordinator as co;
use crate::company::draft::{self, DraftInput};
use crate::company::error::Failure;
use crate::company::folder::{CsprngIds, Folder};
use crate::company::rpc::{known_keys, read_records, read_string};
use crate::company::runs::Run;

/// `promptIdForSession`: the newest prompt routed to the session.
fn prompt_for_session(folder: &Folder, session_id: &str) -> Option<String> {
    let store = folder.store();
    store
        .state()
        .prompts
        .values()
        .filter(|p| p.target_session_id.as_deref() == Some(session_id))
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
        .map(|p| p.id.clone())
}

/// `workstreamOf`: the first task's workstream, else the Contract id.
fn workstream_of(contract: &Value) -> String {
    contract["tasks"][0]["workstreamId"]
        .as_str()
        .or_else(|| contract["id"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// `submitContract` (`companyRuntime.ts:2903-2928`): the draft is committed, then the Advisor
/// reviews it; nothing is implemented until the user approves.
///
/// # Errors
/// `company_payload_unknown_field`, `company_payload_invalid`, `prompt_not_found`; the
/// coordinator's refusals ([`submit_contract_draft`]).
pub async fn submit_contract(
    folder: &Arc<Folder>,
    run: &Run,
    payload: &Map<String, Value>,
) -> Result<Value, Failure> {
    known_keys(payload, &["contract"])?;
    let Some(proposal) = payload.get("contract").and_then(Value::as_object) else {
        return Err(Failure::new(
            "company_payload_invalid",
            "contract must be an object.",
        ));
    };
    let Some(prompt_id) = prompt_for_session(folder, &run.session_id) else {
        return Err(Failure::new(
            "prompt_not_found",
            "This Director run has no prompt to plan against.",
        ));
    };
    draft::check_proposal(proposal)?;
    submit_contract_draft(folder, run, &prompt_id, proposal).await?;
    let contract = folder
        .store()
        .state()
        .contracts
        .values()
        .find(|c| c.prompt_ids.contains(&prompt_id))
        .map(co::to_json);
    if let Some(contract) = contract {
        dispatch_reviewer(
            folder,
            "advisor",
            &contract,
            "Review this Contract and record the verdict with company_architecture_review.",
        )
        .await?;
    }
    Ok(json!({ "accepted": true }))
}

/// `submitContractDraft` (`companyCoordinatorRuntime.ts:541-588`): only the busy Director of the
/// run's epoch, for its own prompt; criteria bind to discovered profiles only.
///
/// # Errors
/// `company_role_forbidden`, `stale_run_epoch`, `director_run_not_active`, `prompt_not_found`,
/// `prompt_session_mismatch`; [`draft::create_contract_draft`]'s refusals; the commit's failure.
pub async fn submit_contract_draft(
    folder: &Folder,
    run: &Run,
    prompt_id: &str,
    proposal: &Map<String, Value>,
) -> Result<(), Failure> {
    let _turn = folder.coordinator.turn().await;
    let state = co::to_json(folder.store().state());
    let session = &state["sessions"][&run.session_id];
    if session["role"] != "director" {
        return Err(Failure::new(
            "company_role_forbidden",
            "Chỉ phiên Director mới được gửi bản nháp Hợp đồng.",
        ));
    }
    let code = session["code"].as_str().unwrap_or_default();
    if session["runEpoch"].as_i64() != Some(run.run_epoch) {
        return Err(Failure::new(
            "stale_run_epoch",
            format!("Director session {code} has moved to another run."),
        ));
    }
    if session["status"] != "busy" {
        return Err(Failure::new(
            "director_run_not_active",
            format!("Director session {code} is not actively planning."),
        ));
    }
    let Some(prompt) = state["prompts"].get(prompt_id) else {
        return Err(Failure::new(
            "prompt_not_found",
            format!("Unknown prompt: {prompt_id}"),
        ));
    };
    if prompt["targetSessionId"]
        .as_str()
        .is_some_and(|t| !t.is_empty() && t != run.session_id)
    {
        return Err(Failure::new(
            "prompt_session_mismatch",
            format!("Prompt {prompt_id} is assigned to another session."),
        ));
    }
    let empty = Map::new();
    let discovered = state["settings"]["verificationProfiles"]
        .as_object()
        .unwrap_or(&empty);
    let bindings = proposal
        .get("verificationProfiles")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let bound = draft::bind_discovered_profiles(discovered, bindings);
    let new_contract_id = CsprngIds.next_id();
    let changes = draft::create_contract_draft(
        &state,
        &DraftInput {
            prompt_id,
            proposal,
            verification_profiles: &bound,
            new_contract_id: &new_contract_id,
        },
    )?;
    co::commit(folder, changes)
}

/// The draft as the Advisor reads it: Node's `JSON.stringify` of these fields in this order
/// (a task without its status and attempts); an absent field is left out.
fn draft_text(contract: &Value) -> String {
    let mut tasks = contract["tasks"].clone();
    for task in tasks.as_array_mut().into_iter().flatten() {
        if let Some(task) = task.as_object_mut() {
            task.remove("status");
            task.remove("attemptIds");
        }
    }
    let fields = [
        ("title", contract.get("title")),
        ("summary", contract.get("summary")),
        ("requirements", contract.get("requirements")),
        ("phases", contract.get("phases")),
        ("tasks", Some(&tasks)),
        ("acceptance", contract.get("acceptance")),
        ("assumptions", contract.get("assumptions")),
        ("decisions", contract.get("decisions")),
        ("risks", contract.get("risks")),
    ];
    let parts: Vec<String> = fields
        .iter()
        .filter_map(|(key, value)| {
            let value = (*value).filter(|v| !v.is_null())?;
            Some(format!("\"{key}\":{value}"))
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// `dispatchReviewer` (`companyRuntime.ts:2236-2270`): a reviewer session of the Contract's
/// workstream gets the instruction (the Advisor also gets the draft itself, which exists only in
/// company state); nothing when the pool is full. The session that took the instruction.
///
/// # Errors
/// The pool's, the brief's and the dispatch's failures.
pub async fn dispatch_reviewer(
    folder: &Folder,
    role: &str,
    contract: &Value,
    instruction: &str,
) -> Result<Option<String>, Failure> {
    let Some(session): Option<CompanySession> =
        acquire_role(folder, role, &workstream_of(contract)).await?
    else {
        return Ok(None);
    };
    let draft = if role == "advisor" {
        format!("\n\nThe draft under review:\n{}", draft_text(contract))
    } else {
        String::new()
    };
    let body = format!(
        "Contract {}, id {}, revision {}. {instruction}{draft}",
        contract["code"].as_str().unwrap_or_default(),
        contract["id"].as_str().unwrap_or_default(),
        contract["revision"],
    );
    let text = crate::company::briefs::compose(folder, &session, &body)?;
    let dist_dir = folder.runs.dist_dir().unwrap_or_default();
    folder
        .runs
        .dispatch(folder, &session.id, &text, "prompt", &[], &dist_dir)
        .await?;
    Ok(Some(session.id))
}

/// `readStringArray`: every element a string, or nothing.
fn read_strings(source: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    source
        .get(key)?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// JS `String(number)` for a revision.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

/// `normalizeIssue` (`companyRuntime.ts:3703-3721`).
fn issue_of(row: &Map<String, Value>) -> Result<Value, Failure> {
    let severity = read_string(row, "severity").filter(|s| matches!(*s, "P0" | "P1" | "P2" | "P3"));
    let (Some(severity), Some(message)) = (severity, read_string(row, "message")) else {
        return Err(Failure::new(
            "company_payload_invalid",
            "Each issue needs a message and a P0-P3 severity.",
        ));
    };
    Ok(json!({
        "severity": severity,
        "requirementIds": read_strings(row, "requirementIds").unwrap_or_default(),
        "evidence": read_strings(row, "evidence").unwrap_or_default(),
        "fix": message,
    }))
}

fn is_blocking(issue: &Value) -> bool {
    matches!(issue["severity"].as_str(), Some("P0" | "P1"))
}

/// One Advisor verdict as the tool sends it.
struct Verdict<'a> {
    contract_id: &'a str,
    revision: f64,
    decision: &'a str,
    issues: Vec<Value>,
    notes: Vec<String>,
}

/// `submitArchitectureReview` (`companyRuntime.ts:2947-2985`): the verdict is recorded; a
/// blocking one leaves the draft in review and goes back to its Director, after this call answers.
///
/// # Errors
/// `company_payload_unknown_field`, `company_payload_invalid`; [`record_review`]'s refusals.
pub async fn submit_architecture_review(
    folder: &Arc<Folder>,
    run: &Run,
    payload: &Map<String, Value>,
) -> Result<Value, Failure> {
    known_keys(
        payload,
        &[
            "contractId",
            "revision",
            "verdict",
            "issues",
            "advisorNotes",
        ],
    )?;
    let revision = payload
        .get("revision")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite());
    let (Some(contract_id), Some(revision), Some(verdict)) = (
        read_string(payload, "contractId"),
        revision,
        read_string(payload, "verdict"),
    ) else {
        return Err(Failure::new(
            "company_payload_invalid",
            "contractId, revision and verdict are required for an architecture review.",
        ));
    };
    if verdict != "approve" && verdict != "changes_requested" {
        return Err(Failure::new(
            "company_payload_invalid",
            format!("Unknown verdict: {verdict}."),
        ));
    }
    let issues = read_records(payload, "issues")
        .unwrap_or_default()
        .into_iter()
        .map(issue_of)
        .collect::<Result<Vec<Value>, Failure>>()?;
    let notes = read_strings(payload, "advisorNotes").unwrap_or_default();
    let input = Verdict {
        contract_id,
        revision,
        decision: verdict,
        issues,
        notes,
    };
    record_review(folder, run, &input).await?;
    let contract = folder
        .store()
        .state()
        .contracts
        .get(contract_id)
        .map(co::to_json);
    if let Some(contract) = contract.filter(|c| c["status"] == "architecture_review") {
        // Handed over after this call answers: the bridge holds the Advisor's answer until
        // the chain it starts returns.
        let (folder, issues) = (Arc::clone(folder), input.issues);
        tokio::spawn(async move {
            if let Err(error) = return_draft(&folder, &contract, &issues).await {
                eprintln!(
                    "[Pixel Agents] returning the draft to its Director failed: {}",
                    error.code
                );
            }
        });
    }
    Ok(json!({ "accepted": true }))
}

/// `submitArchitectureReview` of the coordinator (`companyCoordinatorRuntime.ts:651-697`) with
/// `recordArchitectureReview` (`contractWorkflow.ts:28-121`): at most two blocking reviews send a
/// draft back; a third blocks it; one with only minor findings waits for the user.
///
/// # Errors
/// `company_role_forbidden`, `stale_run_epoch`, `advisor_run_not_active`, `contract_not_found`,
/// `company_revision_conflict`, `contract_review_invalid`, `contract_review_duplicate`.
async fn record_review(folder: &Folder, run: &Run, input: &Verdict<'_>) -> Result<(), Failure> {
    let _turn = folder.coordinator.turn().await;
    let state = co::to_json(folder.store().state());
    let session = &state["sessions"][&run.session_id];
    if session["role"] != "advisor" {
        return Err(Failure::new(
            "company_role_forbidden",
            "Chỉ phiên Advisor mới được gửi đánh giá kiến trúc.",
        ));
    }
    let code = session["code"].as_str().unwrap_or_default();
    if session["runEpoch"].as_i64() != Some(run.run_epoch) {
        return Err(Failure::new(
            "stale_run_epoch",
            format!("Advisor session {code} has moved to another run."),
        ));
    }
    if session["status"] != "busy" {
        return Err(Failure::new(
            "advisor_run_not_active",
            format!("Advisor session {code} is not actively reviewing."),
        ));
    }
    let Some(contract) = state["contracts"].get(input.contract_id) else {
        return Err(Failure::new(
            "contract_not_found",
            format!("Unknown Contract: {}", input.contract_id),
        ));
    };
    let updated = reviewed(contract, input)?;
    co::commit(
        folder,
        vec![co::put("contract", input.contract_id, updated)?],
    )
}

/// The Contract with the review appended and its next status (`recordArchitectureReview`).
fn reviewed(contract: &Value, input: &Verdict<'_>) -> Result<Value, Failure> {
    let code = contract["code"].as_str().unwrap_or_default();
    let current = contract["revision"].as_f64().unwrap_or(f64::NAN);
    if (current - input.revision).abs() > 0.0 || current.is_nan() {
        return Err(Failure::new(
            "company_revision_conflict",
            format!(
                "Contract {code} is at revision {}, not {}.",
                contract["revision"],
                js_number(input.revision)
            ),
        ));
    }
    let status = contract["status"].as_str().unwrap_or_default();
    if status != "architecture_review" {
        return Err(Failure::new(
            "contract_review_invalid",
            format!("Contract {code} is {status}, not in architecture review."),
        ));
    }
    check_review(contract, input)?;
    let reviews = contract["architectureReviews"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if reviews
        .iter()
        .any(|r| r["revision"] == contract["revision"])
    {
        return Err(Failure::new(
            "contract_review_duplicate",
            format!(
                "Contract {code} revision {} already has an Advisor review.",
                js_number(input.revision)
            ),
        ));
    }
    let blocking = input.issues.iter().any(is_blocking);
    let earlier = reviews
        .iter()
        .filter(|r| {
            r["verdict"] == "changes_requested"
                && r["issues"]
                    .as_array()
                    .is_some_and(|i| i.iter().any(is_blocking))
        })
        .count();
    let next = match (blocking, earlier >= 2) {
        (true, true) => "blocked",
        (true, false) => "architecture_review",
        (false, _) => "awaiting_approval",
    };
    let mut updated = contract.clone();
    let mut all = reviews;
    all.push(json!({
        "revision": contract["revision"], "verdict": input.decision, "issues": input.issues,
        "advisorNotes": input.notes, "reviewedAt": co::now(),
    }));
    updated["status"] = json!(next);
    updated["architectureReviews"] = Value::Array(all);
    Ok(updated)
}

/// `validateReviewPayload`.
fn check_review(contract: &Value, input: &Verdict<'_>) -> Result<(), Failure> {
    let known: Vec<&Value> = contract["requirements"]
        .as_array()
        .map_or_default(|r| r.iter().map(|r| &r["id"]).collect());
    let invalid = |m: &str| Failure::new("contract_review_invalid", m);
    let blank = |s: &str| pa_domain::company::work_items::js::js_trim(s).is_empty();
    for issue in &input.issues {
        let evidence: Vec<&str> = issue["evidence"]
            .as_array()
            .map_or_default(|e| e.iter().filter_map(Value::as_str).collect());
        let unknown = issue["requirementIds"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|id| !known.contains(&id)));
        if blank(issue["fix"].as_str().unwrap_or_default())
            || evidence.is_empty()
            || evidence.iter().any(|e| blank(e))
            || unknown
        {
            return Err(invalid(
                "Advisor issues require a fix, evidence, and only Contract requirement IDs.",
            ));
        }
    }
    if input.notes.iter().any(|n| blank(n)) {
        return Err(invalid("Advisor notes cannot be empty."));
    }
    if input.decision == "approve" && input.issues.iter().any(is_blocking) {
        return Err(invalid(
            "An Advisor cannot approve a Contract with P0 or P1 findings.",
        ));
    }
    Ok(())
}

/// `returnDraftToDirector` (`companyRuntime.ts:2988-3008`): the blocking findings, as a
/// follow-up to the Director that wrote the draft.
async fn return_draft(folder: &Folder, contract: &Value, issues: &[Value]) -> Result<(), Failure> {
    let director = {
        let store = folder.store();
        let state = store.state();
        contract["promptIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| state.prompts.get(id.as_str()?)?.target_session_id.clone())
            .find(|id| {
                state
                    .sessions
                    .get(id)
                    .is_some_and(|s| co::wire(&s.role) == "director")
            })
    };
    let Some(director) = director else {
        return Ok(());
    };
    let findings: Vec<String> = issues
        .iter()
        .map(|issue| {
            let ids: Vec<&str> = issue["requirementIds"]
                .as_array()
                .map_or_default(|ids| ids.iter().filter_map(Value::as_str).collect());
            format!(
                "- {} [{}] {}",
                issue["severity"].as_str().unwrap_or_default(),
                ids.join(", "),
                issue["fix"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let text = format!(
        "The Advisor asked for changes to Contract {} revision {}:\n{}\nFix these and submit the whole Contract again with company_submit_contract; it becomes the next revision of the same Contract.",
        contract["code"].as_str().unwrap_or_default(),
        contract["revision"],
        findings.join("\n")
    );
    let dist_dir = folder.runs.dist_dir().unwrap_or_default();
    folder
        .runs
        .dispatch(folder, &director, &text, "follow_up", &[], &dist_dir)
        .await
}
