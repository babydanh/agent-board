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
use serde_json::{Map, Value};

use crate::company::chat::acquire_role;
use crate::company::coordinator as co;
use crate::company::draft::{self, DraftInput};
use crate::company::error::Failure;
use crate::company::folder::{CsprngIds, Folder};
use crate::company::rpc::known_keys;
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
    Ok(serde_json::json!({ "accepted": true }))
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
/// company state); nothing when the pool is full.
///
/// # Errors
/// The pool's, the brief's and the dispatch's failures.
pub async fn dispatch_reviewer(
    folder: &Folder,
    role: &str,
    contract: &Value,
    instruction: &str,
) -> Result<(), Failure> {
    let Some(session): Option<CompanySession> =
        acquire_role(folder, role, &workstream_of(contract)).await?
    else {
        return Ok(());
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
        .await
}
