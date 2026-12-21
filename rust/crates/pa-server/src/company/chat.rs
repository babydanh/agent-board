//! The commands that need a live OMP run (`companyRuntime.ts` + `companyCoordinatorRuntime.ts`):
//! a prompt (a chat prompt as typed; a company prompt at the Director's planning turn or wrapped
//! in its session's role brief), a new chat, resuming an OMP file, and what a session describes
//! about itself.
//!
//! Locking: phase 1 of a prompt holds the coordinator queue; the run effects after it take the
//! queue only around each commit, as Node's `commitRuntimeChanges` does, so a run start never
//! holds other commands for the folder.
//!
//! Scope: stateless; the folder's runs live in [`Folder::runs`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use pa_domain::company::engine::{IdSource as _, PromptSubmission, create_prompt_submission};
use pa_domain::company::pool::{
    AllocationDecision, DEFAULT_POOL_LIMITS, PoolQueueCode, SessionPool, SessionRequest,
};
use pa_domain::company::session_files::{comparable_omp_path, read_omp_session_cwd};
use pa_domain::company::session_log::{session_log_directory, tally_session_tools};
use pa_domain::company::store::FileStore as _;
use pa_domain::company::transcript::{omp_agent_fields, read_omp_transcript};
use pa_domain::company::work_items::js::js_trim;
use pa_domain::company::work_items::scheduler::squad_workstream_role;
use pa_protocol::messages::{
    CompanyRole, CompanySession, CompanySessionStatus, SubmitPromptInput, Task,
};
use serde_json::{Map, Value, json};

use crate::company::briefs;
use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::{CsprngIds, Folder};
use crate::company::os_fs::OsFs;
use crate::company::route::{Route, route_chat, route_company};
use crate::company::runs::StartRequest;

/// `COMPANY_MAX_PROMPT_BYTES`.
const MAX_PROMPT_BYTES: usize = 2 * 1024 * 1024;
/// `COMPANY_PROMPT_TEXT_MEDIA_TYPE`.
const PROMPT_MEDIA_TYPE: &str = "text/plain; charset=utf-8";
/// `AGENT_TOOL_USAGE_LIMIT`.
const TOOL_USAGE_LIMIT: usize = 50;
const SESSION_INFO_TRANSCRIPT_NOTE: &str = "Không hỏi trực tiếp được phiên, nên số liệu lấy từ transcript omp đã lưu. Danh sách kỹ năng chỉ gồm các kỹ năng đã được đọc trong transcript.";
const SESSION_INFO_RECORD_NOTE: &str = "Không hỏi trực tiếp được phiên và không đọc được transcript omp, nên chỉ có số liệu từ bản ghi công ty.";

fn failed(error: impl std::fmt::Display) -> Failure {
    Failure::new("company_command_failed", error.to_string())
}

/// `COMPANY_ROLES`: the roles a session may be opened for.
pub const SESSION_ROLES: [&str; 6] = ["director", "advisor", "worker", "qa", "judge", "chat"];

/// `ROLE_LABELS`.
pub(crate) fn role_label(role: &str) -> &str {
    match role {
        "director" => "Giám đốc",
        "advisor" => "Cố vấn",
        "worker" => "Nhân viên",
        "qa" => "QA",
        "judge" => "Trọng tài",
        "chat" => "Phiên chat",
        other => other,
    }
}

/// `modelRoleOf`: a squad chat session runs on its key's role.
#[must_use]
pub fn model_role(role: &str, workstream_id: &str) -> String {
    if role != "chat" {
        return role.to_owned();
    }
    squad_workstream_role(workstream_id).map_or_else(|| role.to_owned(), |r| co::wire(&r))
}

/// OMP files being opened right now (`resumingOmpFiles`). Scope: per open folder.
#[derive(Default)]
pub struct Resuming(Mutex<HashSet<String>>);

impl Resuming {
    fn claim(&self, key: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned())
    }

    fn release(&self, key: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
    }
}

fn session(folder: &Folder, id: &str) -> Option<CompanySession> {
    folder.store().state().sessions.get(id).cloned()
}

async fn commit_queued(
    folder: &Folder,
    changes: Vec<pa_protocol::messages::CompanyChange>,
) -> Result<(), Failure> {
    let _turn = folder.coordinator.turn().await;
    co::commit(folder, changes)
}

/// `reopenSession`: back for another run at a known epoch.
async fn reopen(
    folder: &Folder,
    mut session: CompanySession,
    run_epoch: i64,
) -> Result<CompanySession, Failure> {
    folder.runs.forget_handoff(&session.id);
    session.run_epoch = run_epoch;
    session.status = CompanySessionStatus::Starting;
    session.last_used_at = co::now();
    commit_queued(
        folder,
        vec![co::put("session", &session.id, co::to_json(&session))?],
    )
    .await?;
    Ok(session)
}

/// `mintSession`.
async fn mint(
    folder: &Folder,
    role: &str,
    workstream_id: &str,
    requested_model: &str,
    run_epoch: i64,
    cwd: Option<String>,
) -> Result<CompanySession, Failure> {
    let _turn = folder.coordinator.turn().await;
    let (mut counters, workspace_key) = {
        let store = folder.store();
        (
            co::to_json(&store.state().counters),
            store.workspace_key().to_owned(),
        )
    };
    let counter = counters["session"].as_i64().unwrap_or(0) + 1;
    counters["session"] = json!(counter);
    let id = CsprngIds.next_id();
    let mut value = json!({
        "id": id,
        "code": format!("S{counter}"),
        "name": format!("{} S{counter}", role_label(role)),
        "role": role,
        "workstreamId": workstream_id,
        "workspaceKey": workspace_key,
        "requestedModel": requested_model,
        "runEpoch": run_epoch,
        "status": "starting",
        "lastUsedAt": co::now(),
    });
    if let Some(cwd) = cwd {
        value["cwd"] = json!(cwd);
    }
    let minted: CompanySession = serde_json::from_value(value.clone()).map_err(failed)?;
    co::commit(
        folder,
        vec![
            co::put("session", &id, value)?,
            co::put("counters", "counters", counters)?,
        ],
    )?;
    Ok(minted)
}

/// `archiveSession`: a pool slot is freed.
async fn archive(folder: &Folder, mut session: CompanySession) -> Result<(), Failure> {
    if let Some(run) = folder.runs.of(&session.id) {
        folder.runs.stop(folder, &run).await;
    }
    session.status = CompanySessionStatus::Archived;
    session.last_used_at = co::now();
    commit_queued(
        folder,
        vec![co::put("session", &session.id, co::to_json(&session))?],
    )
    .await
}

fn plan(folder: &Folder, request: &SessionRequest) -> AllocationDecision {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    for session in folder.store().state().sessions.values() {
        pool.upsert(session.clone());
    }
    pool.plan(request)
}

/// The model a role's profile asks for (`profileFor`).
fn requested_model(folder: &Folder, profile_role: &str) -> Result<String, Failure> {
    let requested = folder
        .store()
        .state()
        .settings
        .role_profiles
        .get(profile_role)
        .map(|p| p.requested_model.clone());
    requested.ok_or_else(|| {
        Failure::new(
            "role_profile_missing",
            format!("No role profile is configured for {profile_role}."),
        )
    })
}

/// `acquireWorkerSession`: the task's own session unless archived, else the pool's reuse
/// (reopened) or a new worker. None when the pool is full: the task's lock and leases go back so
/// it keeps its place in the queue.
pub(crate) async fn acquire_worker(
    folder: &Folder,
    task: &Task,
) -> Result<Option<CompanySession>, Failure> {
    let pinned = task
        .session_id
        .as_deref()
        .and_then(|id| session(folder, id));
    if let Some(pinned) = pinned.filter(|s| s.status != CompanySessionStatus::Archived) {
        return Ok(Some(pinned));
    }
    let worker = acquire_role(folder, "worker", &task.workstream_id).await?;
    if worker.is_none() {
        folder.runs.release_task(&task.id);
    }
    Ok(worker)
}

/// `acquireReviewerSession` (`companyRuntime.ts:2272-2290`), also the pool half of
/// `acquireWorkerSession`: the pool's reuse (reopened at its next epoch) or a new session for
/// `role` in `workstream_id`; none when the pool is full.
///
/// # Errors
/// `role_profile_missing`; the commit's failure.
pub(crate) async fn acquire_role(
    folder: &Folder,
    role: &str,
    workstream_id: &str,
) -> Result<Option<CompanySession>, Failure> {
    let company_role: CompanyRole = serde_json::from_value(json!(role)).map_err(failed)?;
    let request = SessionRequest {
        role: company_role,
        workstream_id: workstream_id.to_owned(),
        requested_model: requested_model(folder, role)?,
        prefer_session_id: None,
        pinned_session_ids: Vec::new(),
        require_live_runner: Some(true),
    };
    match plan(folder, &request) {
        AllocationDecision::Queue { .. } => Ok(None),
        AllocationDecision::Reuse {
            session, run_epoch, ..
        } => reopen(folder, *session, run_epoch).await.map(Some),
        AllocationDecision::Allocate {
            archive_candidates,
            run_epoch,
            mint: wanted,
            ..
        } => {
            for candidate in archive_candidates {
                archive(folder, candidate).await?;
            }
            let minted = mint(
                folder,
                role,
                workstream_id,
                &wanted.requested_model,
                run_epoch,
                None,
            );
            minted.await.map(Some)
        }
    }
}

/// `acquireNewSession`.
async fn acquire_new(
    folder: &Folder,
    role: &str,
    workstream_id: &str,
    cwd: Option<String>,
) -> Result<CompanySession, Failure> {
    let requested = requested_model(folder, &model_role(role, workstream_id))?;
    let company_role: CompanyRole = serde_json::from_value(json!(role)).map_err(failed)?;
    let request = SessionRequest {
        role: company_role,
        workstream_id: workstream_id.to_owned(),
        requested_model: requested,
        prefer_session_id: None,
        pinned_session_ids: Vec::new(),
        require_live_runner: Some(true),
    };
    let mut decision = plan(folder, &request);
    if matches!(
        &decision,
        AllocationDecision::Queue {
            code: PoolQueueCode::LiveLimit,
            ..
        }
    ) && role == "chat"
        && folder.runs.park_one_idle(folder).await
    {
        decision = plan(folder, &request);
    }
    match decision {
        AllocationDecision::Queue { detail, .. } => Err(Failure::new("company_pool_full", detail)),
        AllocationDecision::Reuse {
            session, run_epoch, ..
        } => {
            let live = folder.runs.live(&session.id, session.run_epoch).is_some();
            if session.status != CompanySessionStatus::Parked && live {
                return Ok(*session);
            }
            reopen(folder, *session, run_epoch).await
        }
        AllocationDecision::Allocate {
            archive_candidates,
            run_epoch,
            mint: wanted,
            ..
        } => {
            for candidate in archive_candidates {
                archive(folder, candidate).await?;
            }
            mint(
                folder,
                role,
                workstream_id,
                &wanted.requested_model,
                run_epoch,
                cwd,
            )
            .await
        }
    }
}

/// `acquireSession`: the routed session (a parked one reopened at the next epoch), else a new
/// one for the route's role in its workstream.
async fn acquire(
    folder: &Folder,
    route: &Route,
    prompt_id: &str,
) -> Result<CompanySession, Failure> {
    if let Some(existing) = route
        .target_session_id
        .as_deref()
        .and_then(|id| session(folder, id))
    {
        if existing.status == CompanySessionStatus::Parked {
            let epoch = existing.run_epoch + 1;
            return reopen(folder, existing, epoch).await;
        }
        return Ok(existing);
    }
    let short: String = prompt_id.chars().take(8).collect();
    let prefix = if route.role == "chat" { "chat" } else { "ws" };
    let workstream = route
        .workstream_id
        .clone()
        .unwrap_or_else(|| format!("{prefix}-{short}"));
    acquire_new(folder, &route.role, &workstream, None).await
}

/// Phase 1 of `submitPrompt`: the prompt and its raw text are durable before anything runs.
async fn record_prompt(folder: &Folder, input: SubmitPromptInput) -> Result<String, Failure> {
    let _turn = folder.coordinator.turn().await;
    if input.text.len() > MAX_PROMPT_BYTES {
        return Err(Failure::new(
            "prompt_too_large",
            format!("Prompt vượt quá {MAX_PROMPT_BYTES} byte."),
        ));
    }
    if js_trim(&input.text).is_empty() {
        return Err(Failure::new(
            "invalid_prompt",
            "Nội dung prompt không được để trống.",
        ));
    }
    let target = input.target_session_id.as_deref().filter(|t| !t.is_empty());
    if co::wire(&input.delivery) != "prompt" && target.is_none() {
        return Err(Failure::new(
            "prompt_target_required",
            "Prompt điều hướng và theo dõi yêu cầu một phiên đích được chỉ định rõ ràng.",
        ));
    }
    {
        let store = folder.store();
        let state = store.state();
        if let Some(id) = target.filter(|id| !state.sessions.contains_key(*id)) {
            return Err(Failure::new(
                "session_not_found",
                format!("Unknown target session: {id}"),
            ));
        }
        let contract = input
            .target_contract_id
            .as_deref()
            .filter(|c| !c.is_empty());
        if let Some(id) = contract.filter(|id| !state.contracts.contains_key(*id)) {
            return Err(Failure::new(
                "contract_not_found",
                format!("Unknown target Contract: {id}"),
            ));
        }
    }
    let artifact = folder
        .store()
        .write_artifact(input.text.as_bytes(), PROMPT_MEDIA_TYPE)?;
    let result = {
        let store = folder.store();
        create_prompt_submission(
            store.state(),
            &PromptSubmission {
                prompt: input,
                raw_text_artifact_id: artifact,
                now: co::now(),
            },
            &mut CsprngIds,
        )
    };
    let event = result.events.into_iter().next().ok_or_else(|| {
        Failure::new(
            "prompt_commit_failed",
            "Chuyển trạng thái prompt không tạo ra sự kiện nào.",
        )
    })?;
    let id = co::to_json(&event.changes)
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["entity"] == "prompt" && c["op"] == "put")
        .and_then(|c| c["id"].as_str().map(str::to_owned))
        .ok_or_else(|| {
            Failure::new(
                "prompt_commit_failed",
                "Chuyển trạng thái prompt không tạo được bản ghi prompt.",
            )
        })?;
    co::commit_event(folder, &event)?;
    Ok(id)
}

/// `assertAttachmentsSupported`: some configured model must take images.
///
/// # Errors
/// The catalog read's failure, `attachments_unsupported`.
async fn assert_attachments_supported(folder: &Folder, dist_dir: &Path) -> Result<(), Failure> {
    let catalog = folder.runs.model_catalog(folder, dist_dir).await?;
    let takes_images = catalog.iter().any(|entry| {
        entry["credentialsConfigured"] == json!(true) && entry["acceptsImages"] == json!(true)
    });
    if takes_images {
        return Ok(());
    }
    Err(Failure::new(
        "attachments_unsupported",
        "Không có mô hình nào được cấu hình để nhận tệp đính kèm hình ảnh, nên prompt này không thể được gửi đi.",
    ))
}

fn routing_state(folder: &Folder) -> Value {
    let store = folder.store();
    let state = store.state();
    let sessions: Map<String, Value> = state
        .sessions
        .iter()
        .map(|(k, v)| (k.clone(), co::to_json(v)))
        .collect();
    let contracts: Map<String, Value> = state
        .contracts
        .iter()
        .map(|(k, v)| (k.clone(), co::to_json(v)))
        .collect();
    json!({ "sessions": sessions, "contracts": contracts })
}

/// `submitPrompt` + `onPromptSubmitted`; the session that took the prompt.
///
/// # Errors
/// Node's validation refusals, `prompt_undeliverable`, the pool's and the run's failures;
/// `attachments_unsupported` or an attachment refusal; a company turn's `role_profile_missing`
/// or `role_tools_policy_conflict`.
pub async fn submit(
    folder: &Folder,
    dist_dir: &Path,
    prompt: &Map<String, Value>,
    request_id: &str,
) -> Result<Option<String>, Failure> {
    let chat = prompt.get("mode").and_then(Value::as_str) == Some("chat");
    let mut raw = prompt.clone();
    if !raw.get("requestId").is_some_and(Value::is_string) {
        raw.insert("requestId".to_owned(), json!(request_id));
    }
    let input: SubmitPromptInput = serde_json::from_value(Value::Object(raw))
        .map_err(|_| Failure::new("invalid_prompt", "Cần có nội dung prompt và cách gửi."))?;
    if input.attachments.as_ref().is_some_and(|a| !a.is_empty()) {
        assert_attachments_supported(folder, dist_dir).await?;
    }
    let (text, delivery, target, contract) = (
        input.text.clone(),
        co::wire(&input.delivery),
        input.target_session_id.clone(),
        input.target_contract_id.clone(),
    );
    let prompt_id = record_prompt(folder, input).await?;
    let target = target.as_deref().filter(|t| !t.is_empty());
    let routed = if chat {
        route_chat(&routing_state(folder), &delivery, target)
    } else {
        let contract = contract.as_deref().filter(|c| !c.is_empty());
        route_company(&routing_state(folder), &delivery, target, contract)
    };
    let route = routed.map_err(|reason| Failure::new("prompt_undeliverable", reason))?;
    let session = acquire(folder, &route, &prompt_id).await?;
    let (attachments, stored) = {
        let _turn = folder.coordinator.turn().await;
        let stored = folder.store().state().prompts.get(&prompt_id).cloned();
        let stored = stored.ok_or_else(|| {
            Failure::new(
                "prompt_commit_failed",
                "Không đọc lại được prompt đã commit.",
            )
        })?;
        let mut value = co::to_json(&stored);
        value["targetSessionId"] = json!(session.id);
        if let Some(contract) = &route.target_contract_id {
            value["targetContractId"] = json!(contract);
        }
        value["routingReason"] = json!(route.reason);
        co::commit(folder, vec![co::put("prompt", &prompt_id, value)?])?;
        (stored.attachments.clone().unwrap_or_default(), stored)
    };
    // A chat prompt reaches its session as typed; a company prompt is wrapped in the role brief
    // (and the planning rules for the Director).
    let turn = if chat {
        text
    } else if co::wire(&session.role) == "director" {
        briefs::planning(folder, &session, &stored, &text)?
    } else {
        briefs::compose(folder, &session, &text)?
    };
    folder
        .runs
        .dispatch(
            folder,
            &session.id,
            &turn,
            &delivery,
            &attachments,
            dist_dir,
        )
        .await?;
    Ok(Some(session.id))
}

/// `openChatSession`: a session with no turn, on a fresh or a resumed OMP session. A non-chat
/// `role` opens a standalone session in its own squad workstream; a squad names its workstream
/// (`workstream_key`) so the pool reuses its parked session for the same repo and role.
///
/// # Errors
/// The pool's and the run's failures.
pub async fn open_chat(
    folder: &Folder,
    dist_dir: &Path,
    resume_file: Option<&str>,
    cwd: Option<String>,
    role: &str,
    workstream_key: Option<&str>,
) -> Result<String, Failure> {
    let workstream = workstream_key.map_or_else(
        || {
            let kind = if role == "chat" { "chat" } else { "squad" };
            format!("{kind}-{}", CsprngIds.next_id())
        },
        str::to_owned,
    );
    let session = acquire_new(folder, role, &workstream, cwd).await?;
    if folder.runs.live(&session.id, session.run_epoch).is_none() {
        let request = StartRequest {
            session: &session,
            first_turn: None,
            persist: true,
            resume_file,
            dist_dir,
        };
        folder.runs.start(folder, request).await?;
    }
    Ok(session.id)
}

/// The session calls the work items and squad slices make of the folder's runtime
/// (`rust/workItems.ts:285-318`): `submit`, `openChat`, `wake`, `park`; the `result` they get.
///
/// # Errors
/// The runtime's refusal; `command_invalid` for a call with missing or wrong fields;
/// `owner_unavailable` for any other method.
pub async fn squad_reverse(
    folder: &Folder,
    dist_dir: &Path,
    method: &str,
    params: &Value,
) -> Result<Value, Failure> {
    let field = |key: &str| params.get(key).and_then(Value::as_str);
    let invalid = || {
        Failure::new(
            "command_invalid",
            format!("{method}: thiếu hoặc sai tham số."),
        )
    };
    match method {
        "submit" => {
            let mut prompt = Map::new();
            for (to, from) in [
                ("requestId", "requestId"),
                ("text", "text"),
                ("targetSessionId", "sessionId"),
                ("mode", "mode"),
            ] {
                prompt.insert(to.to_owned(), json!(field(from).ok_or_else(invalid)?));
            }
            prompt.insert("delivery".to_owned(), json!("prompt"));
            let request_id = field("requestId").unwrap_or_default();
            submit(folder, dist_dir, &prompt, request_id).await?;
            Ok(Value::Null)
        }
        "openChat" => {
            let role = field("role").filter(|r| SESSION_ROLES.contains(r));
            let cwd = field("cwd")
                .map(|c| resolve_folder_cwd(c, &folder.path))
                .transpose()?;
            let id = open_chat(
                folder,
                dist_dir,
                None,
                cwd,
                role.ok_or_else(invalid)?,
                field("workstreamKey"),
            );
            Ok(json!(id.await?))
        }
        "park" => {
            let id = field("sessionId").ok_or_else(invalid)?;
            Ok(json!(
                crate::company::sweep::park_squad_session(folder, id).await
            ))
        }
        "wake" => wake(folder, dist_dir, field("sessionId").ok_or_else(invalid)?)
            .await
            .map(|()| Value::Null),
        _ => Err(Failure::new(
            "owner_unavailable",
            format!("{method}: phiên điều phối chưa chạy trên engine rust."),
        )),
    }
}

/// `wake` of `rust/workItems.ts:354-364`: a parked session reopened in its checkout, as the same
/// session; any other session is left as it is.
async fn wake(folder: &Folder, dist_dir: &Path, session_id: &str) -> Result<(), Failure> {
    let Some(parked) = session(folder, session_id) else {
        return Ok(());
    };
    let Some(cwd) = parked.cwd.clone() else {
        return Ok(());
    };
    if parked.status != CompanySessionStatus::Parked {
        return Ok(());
    }
    let role = co::wire(&parked.role);
    let key = pa_domain::company::work_items::scheduler::squad_workstream_key(parked.role, &cwd);
    let cwd = resolve_folder_cwd(&cwd, &folder.path)?;
    let reopened = open_chat(folder, dist_dir, None, Some(cwd), &role, Some(&key)).await?;
    if reopened != session_id {
        return Err(Failure::new(
            "company_command_failed",
            "Phiên đã đậu chưa mở lại được.",
        ));
    }
    Ok(())
}

/// `resolveFolderCwd` (`folderScope.ts:160-175`): an existing directory that is the folder
/// root, lies inside it, or (for a git repo root) lies in its sibling `<root>.worktrees`
/// (`inFolder`, `folderScope.ts:145-152`). Both paths are canonical, so a junction out is refused.
///
/// # Errors
/// `cwd_invalid` (missing, not a directory), `cwd_outside_folder`, with Node's texts.
pub fn resolve_folder_cwd(cwd: &str, root: &str) -> Result<String, Failure> {
    let invalid = || {
        Failure::new(
            "cwd_invalid",
            "Thư mục làm việc phải là một thư mục có thật trên máy này.",
        )
    };
    let canonical = OsFs.canonicalize(Path::new(cwd)).map_err(|_| invalid())?;
    let root = OsFs
        .canonicalize(Path::new(root))
        .unwrap_or_else(|_| PathBuf::from(root));
    let sibling = {
        let mut name = root.as_os_str().to_owned();
        name.push(".worktrees");
        PathBuf::from(name)
    };
    let inside = canonical.starts_with(&root)
        || (root.join(".git").exists() && canonical.starts_with(&sibling));
    if !inside {
        return Err(Failure::new(
            "cwd_outside_folder",
            "Thư mục làm việc phải là thư mục của workspace này hoặc nằm bên trong nó.",
        ));
    }
    if !canonical.is_dir() {
        return Err(invalid());
    }
    Ok(canonical.to_string_lossy().into_owned())
}

/// `resolveFolderCwd`, `None` when it is refused.
fn folder_cwd(cwd: &str, root: &str) -> Option<String> {
    resolve_folder_cwd(cwd, root).ok()
}

enum Target {
    Open,
    Focus(String),
    Reopen(String, &'static str, i64),
}

/// `resumeOmpSession` for a file already proven to lie in an OMP sessions folder.
///
/// # Errors
/// `omp_session_resuming`, `omp_session_archived`, the open's or the reopen's failure.
pub async fn resume_omp(
    folder: &Folder,
    home: &Path,
    dist_dir: &Path,
    resolved: &Path,
) -> Result<String, Failure> {
    let key = comparable_omp_path(resolved);
    let target = {
        let _turn = folder.coordinator.turn().await;
        let existing = folder
            .store()
            .state()
            .sessions
            .values()
            .find(|s| {
                s.native_session_path
                    .as_deref()
                    .is_some_and(|p| comparable_omp_path(Path::new(p)) == key)
            })
            .cloned();
        let busy = || {
            Failure::new(
                "omp_session_resuming",
                "Phiên OMP này đang được mở; thử lại sau.",
            )
        };
        match existing {
            None => {
                if !folder.resuming.claim(&key) {
                    return Err(busy());
                }
                Target::Open
            }
            Some(s) if s.status == CompanySessionStatus::Archived => {
                return Err(Failure::new(
                    "omp_session_archived",
                    "Phiên OMP này thuộc một phiên đã lưu trữ nên không thể mở lại.",
                ));
            }
            Some(s)
                if co::wire(&s.role) != "chat"
                    || !matches!(
                        co::wire(&s.status).as_str(),
                        "parked" | "stopped" | "crashed"
                    ) =>
            {
                Target::Focus(s.id)
            }
            Some(s) => {
                if !folder.resuming.claim(&key) {
                    return Err(busy());
                }
                let action = if s.status == CompanySessionStatus::Parked {
                    "resume"
                } else {
                    "restart"
                };
                Target::Reopen(s.id, action, s.run_epoch)
            }
        }
    };
    let opened = match target {
        Target::Focus(id) => return Ok(id),
        Target::Open => {
            let file = resolved.to_string_lossy().into_owned();
            let cwd =
                read_omp_session_cwd(&OsFs, resolved).and_then(|c| folder_cwd(&c, &folder.path));
            open_chat(folder, dist_dir, Some(&file), cwd, "chat", None).await
        }
        Target::Reopen(id, action, epoch) => {
            #[allow(clippy::cast_precision_loss, reason = "run epochs are small integers")]
            let epoch = epoch as f64;
            co::control_session(folder, home, dist_dir, &id, action, epoch)
                .await
                .map(|()| id)
        }
    };
    folder.resuming.release(&key);
    opened
}

/// `toolUsageOf`.
fn tool_usage(tools: &[(String, usize)]) -> Value {
    let mut usage: Vec<&(String, usize)> = tools.iter().collect();
    usage.sort_by(|l, r| r.1.cmp(&l.1).then_with(|| l.0.cmp(&r.0)));
    Value::Array(
        usage
            .into_iter()
            .take(TOOL_USAGE_LIMIT)
            .map(|(name, count)| json!({ "name": name, "count": count }))
            .collect(),
    )
}

/// `sessionInfo`: the live run is asked first; without one, the saved transcript or the record.
///
/// # Errors
/// `session_not_found`.
pub async fn session_info(folder: &Folder, id: &str) -> Result<Value, Failure> {
    let session = session(folder, id)
        .ok_or_else(|| Failure::new("session_not_found", format!("Unknown session: {id}")))?;
    let directory = session_log_directory(folder.store().namespace_dir());
    let tally = tally_session_tools(&OsFs, &directory, id).unwrap_or_default();
    let usage = tool_usage(&tally.tools);
    let at = co::now();
    if let Some(run) = folder.runs.of(id) {
        let answer = match run.bridge() {
            Ok(bridge) => bridge.request_session_info().await.ok(),
            Err(_) => None,
        };
        if let Some(live) = answer.and_then(|raw| serde_json::from_str::<Value>(&raw).ok()) {
            let mut info = json!({ "cwd": live["cwd"], "launchCwd": folder.path });
            for key in ["model", "thinking"] {
                if let Some(value) = live.get(key).filter(|v| !v.is_null()) {
                    info[key] = value.clone();
                }
            }
            let file = live
                .get("sessionFile")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| session.native_session_path.clone());
            if let Some(file) = file {
                info["sessionFile"] = json!(file);
            }
            info["tools"] = live.get("tools").cloned().unwrap_or_else(|| json!([]));
            let used: HashSet<&str> = tally.skills.iter().map(|(name, _)| name.as_str()).collect();
            let skills: Vec<Value> = live["skills"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|skill| {
                    let name = skill["name"].as_str().unwrap_or_default();
                    let mut entry = json!({ "name": name });
                    if let Some(description) = skill.get("description").filter(|d| !d.is_null()) {
                        entry["description"] = description.clone();
                    }
                    entry["used"] = json!(used.contains(name));
                    entry
                })
                .collect();
            info["skills"] = json!(skills);
            info["toolUsage"] = usage;
            info["collectedFrom"] = json!("live");
            info["collectedAt"] = json!(at);
            return Ok(info);
        }
    }
    let file = session.native_session_path.clone();
    let transcript = file
        .as_deref()
        .and_then(|f| read_omp_transcript(&OsFs, Path::new(f)).ok())
        .map(|summary| omp_agent_fields(&summary));
    let model = transcript
        .as_ref()
        .and_then(|t| t.model.clone())
        .or_else(|| session.effective_model.clone())
        .unwrap_or_else(|| session.requested_model.clone());
    let mut info = json!({
        "cwd": session.cwd.clone().unwrap_or_else(|| folder.path.clone()),
        "launchCwd": folder.path,
        "model": model,
    });
    if let Some(thinking) = transcript.as_ref().and_then(|t| t.thinking.clone()) {
        info["thinking"] = json!(thinking);
    }
    if let Some(file) = &file {
        info["sessionFile"] = json!(file);
    }
    if let Some(fields) = &transcript {
        info["tools"] = co::to_json(&fields.tools);
        info["skills"] = co::to_json(&fields.skills);
    }
    info["toolUsage"] = usage;
    info["collectedFrom"] = json!("transcript");
    info["collectedAt"] = json!(at);
    info["note"] = json!(if transcript.is_some() {
        SESSION_INFO_TRANSCRIPT_NOTE
    } else {
        SESSION_INFO_RECORD_NOTE
    });
    Ok(info)
}
