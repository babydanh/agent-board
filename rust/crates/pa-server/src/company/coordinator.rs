//! The coordinator runtime under `--engine rust` (`companyCoordinatorRuntime.ts` with the
//! effects of `companyRuntime.ts` its commands need): the per-folder write queue, the journaled
//! commit and its `companyStateChanged`, recovery when a folder opens, and the commands that need
//! no native run (rename, settings, question answer, contract rejection, session control, prompt
//! cancel).
//!
//! Scope: one [`Coordinator`] per open folder, owned by its [`Folder`] (dropped with it); nothing
//! per socket or per Node generation. No native run exists under this engine yet, so every
//! runtime effect takes Node's "no live run" branch, and a command whose effect would start a run
//! (a chat reopen, a contract approval) answers `engine_rust_pending` before anything durable moves.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use pa_domain::company::engine::{
    EngineEvent, IdSource as _, TransitionAction, answer_question as answer_transition,
    approve_contract, control_session as control_transition,
};
use pa_domain::company::pool::session_holds_runner;
use pa_domain::company::session_files::{OmpEnv, omp_sessions_root, remove_session_file_within};
use pa_domain::company::session_log::{
    SessionLogInput, is_session_log_id, remove_session_log, session_log_directory,
};
use pa_domain::company::state::CompanyEvent;
use pa_domain::company::work_items::js::{js_trim, to_iso_string};
use pa_protocol::messages::{
    CompanyChange, CompanySession, CompanySessionLogEntryKind, QuestionAnswerInput,
};
use pa_rpc::RpcError;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::company::error::Failure;
use crate::company::folder::{CsprngIds, Folder};
use crate::company::os_fs::OsFs;
use crate::company::runs::{Run, StartRequest, bridge_failure};

/// `COMPANY_SESSION_NAME_MAX_LENGTH` (UTF-16 units).
const SESSION_NAME_MAX: usize = 60;
/// `REQUIRED_ROLES` with `ROLE_TOOL_POLICIES`.
const ROLE_POLICIES: [(&str, &str); 6] = [
    ("director", "read-only"),
    ("advisor", "read-only"),
    ("worker", "scoped-write"),
    ("qa", "verification-only"),
    ("judge", "read-only"),
    ("chat", "omp"),
];
/// `SESSION_ACTION_LABELS` (`labels.ts`).
const ACTION_LABELS: [(&str, &str); 7] = [
    ("pause", "tạm dừng"),
    ("resume", "tiếp tục"),
    ("kill", "dừng"),
    ("restart", "khởi động lại"),
    ("archive", "lưu trữ"),
    ("interrupt", "ngắt lượt"),
    ("delete", "xoá"),
];
/// `SESSION_STATUS_LABELS` (`labels.ts`).
const STATUS_LABELS: [(&str, &str); 11] = [
    ("parked", "đang đậu"),
    ("starting", "đang khởi động"),
    ("idle", "rảnh"),
    ("busy", "đang bận"),
    ("waiting_input", "đang chờ phản hồi"),
    ("pausing", "đang tạm dừng"),
    ("paused", "đã tạm dừng"),
    ("stopping", "đang dừng"),
    ("stopped", "đã dừng"),
    ("crashed", "đã sập"),
    ("archived", "đã lưu trữ"),
];
/// `CHAT_REOPEN_WITHOUT_FILE_MESSAGE`.
const CHAT_REOPEN_WITHOUT_FILE: &str =
    "Phiên chat này chưa có file phiên OMP nên không thể mở lại.";
/// What `recover` logs for a session a dead board left holding a runner.
const CRASHED_ON_RESTART: &str =
    "Phiên đã sập: tiến trình không còn chạy sau khi máy chủ khởi động lại.";

/// `owner_unavailable`: a reverse call that needs the coordinator's runtime, which this
/// engine does not run yet.
#[must_use]
pub fn reverse_unavailable(service: &str, method: &str) -> RpcError {
    RpcError::service(
        "CompanyError",
        Some("owner_unavailable"),
        format!("{service}.{method}: phiên điều phối chưa chạy trên engine rust."),
    )
}

/// Where a folder's frames go (the registry tags them with the folder and broadcasts them).
pub type Sink = Arc<dyn Fn(&Value) + Send + Sync>;

/// The write queue (Node's `serialize`) and the frame sink of one folder.
#[derive(Default)]
pub struct Coordinator {
    queue: tokio::sync::Mutex<()>,
    sink: Arc<OnceLock<Sink>>,
}

impl Coordinator {
    /// Sets where the folder's frames go (once, when the registry opens the folder).
    pub fn set_sink(&self, sink: Sink) {
        let _ = self.sink.set(sink);
    }

    /// Where the folder's frames go, for a writer that outlives a borrow of the folder.
    #[must_use]
    pub fn sink_slot(&self) -> Arc<OnceLock<Sink>> {
        Arc::clone(&self.sink)
    }

    /// Sends one frame to the folder's surfaces.
    pub fn emit(&self, frame: &Value) {
        if let Some(sink) = self.sink.get() {
            sink(frame);
        }
    }

    /// Waits for the folder's write queue (Node's `serialize`).
    pub async fn turn(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.queue.lock().await
    }

    fn send(&self, frame: &Value) {
        self.emit(frame);
    }
}

/// `new Date().toISOString()`.
pub(crate) fn now() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    to_iso_string(ms)
}

/// The wire spelling of an enum value.
pub(crate) fn wire<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn label(table: &[(&str, &'static str)], key: &str) -> String {
    table
        .iter()
        .find(|(k, _)| *k == key)
        .map_or_else(|| key.to_owned(), |(_, v)| (*v).to_owned())
}

/// JS `String(n)` for the numbers a command carries.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

/// Node's `!==` between a stored integer and the number a command carried.
#[allow(
    clippy::cast_precision_loss,
    clippy::float_cmp,
    reason = "revisions and epochs are small integers; JS compares the numbers exactly"
)]
fn same_number(stored: i64, given: f64) -> bool {
    stored as f64 == given
}

/// One `CompanyChange` from Node's JSON shape.
fn change(
    entity: &str,
    op: &str,
    id: &str,
    value: Option<Value>,
) -> Result<CompanyChange, Failure> {
    let mut raw = json!({ "entity": entity, "op": op, "id": id });
    if let Some(value) = value {
        raw["value"] = value;
    }
    serde_json::from_value(raw)
        .map_err(|e| Failure::new("company_command_failed", format!("{entity} change: {e}")))
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

pub(crate) fn put(entity: &str, id: &str, value: Value) -> Result<CompanyChange, Failure> {
    change(entity, "put", id, Some(value))
}

/// `makeEvent` + `commit`: one journaled event, then `companyStateChanged` (callers hold the queue,
/// or own the folder before anyone else can reach it).
///
/// # Errors
/// The store's commit failure.
pub fn commit(folder: &Folder, changes: Vec<CompanyChange>) -> Result<(), Failure> {
    if changes.is_empty() {
        return Ok(());
    }
    let event = {
        let mut store = folder.store();
        let revision = store.state().revision;
        let event = CompanyEvent {
            id: CsprngIds.next_id(),
            sequence: revision + 1,
            at: now(),
            base_revision: revision,
            changes,
        };
        store.commit(&event)?;
        event
    };
    state_changed(folder, &event);
    Ok(())
}

pub(crate) fn commit_event(folder: &Folder, event: &CompanyEvent) -> Result<(), Failure> {
    folder.store().commit(event)?;
    state_changed(folder, event);
    Ok(())
}

/// `onStateChanged`: the frame every authorized surface applies.
fn state_changed(folder: &Folder, event: &CompanyEvent) {
    folder.coordinator.send(&json!({
        "type": "companyStateChanged",
        "revision": event.sequence,
        "changes": event.changes,
    }));
}

/// `logEntry`: one state line in the session's board log, then `companySessionLog`. Written by
/// the folder's log writer, after the text and tool entries queued before it.
async fn log_state(
    folder: &Folder,
    session_id: &str,
    run_epoch: i64,
    task_id: Option<String>,
    text: &str,
) {
    let mut input = SessionLogInput::new(CompanySessionLogEntryKind::State, run_epoch, text);
    input.task_id = task_id;
    folder
        .runs
        .log(folder)
        .record_written(session_id, input)
        .await;
}

/// `recover` + the first dispatch pass's commit (`reconcileInterruptedWork`): a session a dead
/// board left holding a runner is crashed, its running attempts interrupted, pending questions
/// cancelled. Work is never resumed. Called once when the folder opens, before any command.
pub fn recover(folder: &Folder) {
    let at = now();
    let (changes, crashed) = {
        let store = folder.store();
        let state = store.state();
        let mut changes = Vec::new();
        let mut crashed = Vec::new();
        for session in state.sessions.values().filter(|s| session_holds_runner(s)) {
            let mut value = to_json(session);
            value["status"] = json!("crashed");
            value["lastUsedAt"] = json!(at);
            changes.push(put("session", &session.id, value));
            crashed.push(session.clone());
        }
        for attempt in state
            .attempts
            .values()
            .filter(|a| wire(&a.status) == "running")
        {
            let mut value = to_json(attempt);
            value["status"] = json!("interrupted");
            value["endedAt"] = json!(at);
            value["error"] = json!("The run did not survive a restart.");
            changes.push(put("attempt", &attempt.id, value));
        }
        for question in state
            .questions
            .values()
            .filter(|q| wire(&q.status) == "pending")
        {
            let mut value = to_json(question);
            value["status"] = json!("cancelled");
            value["resolvedAt"] = json!(at);
            changes.push(put("question", &question.id, value));
        }
        (changes, crashed)
    };
    for session in &crashed {
        let task = session.active_task_id.clone();
        {
            // Recovery runs before any command, so the line is queued, not awaited.
            let mut input = SessionLogInput::new(
                CompanySessionLogEntryKind::State,
                session.run_epoch,
                CRASHED_ON_RESTART,
            );
            input.task_id = task;
            folder.runs.log(folder).record(&session.id, input);
        }
    }
    let result = changes
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .and_then(|changes| commit(folder, changes));
    if let Err(error) = result {
        eprintln!(
            "[Pixel Agents] recovery of {} not committed: {}",
            folder.path,
            error.message.unwrap_or(error.code)
        );
    }
}

fn session_of(folder: &Folder, id: &str) -> Result<CompanySession, Failure> {
    folder
        .store()
        .state()
        .sessions
        .get(id)
        .cloned()
        .ok_or_else(|| Failure::new("session_not_found", format!("Unknown session: {id}")))
}

/// `renameSession`.
///
/// # Errors
/// `session_not_found`, `session_name_invalid`, the commit's failure.
pub async fn rename(folder: &Folder, id: &str, name: &str) -> Result<(), Failure> {
    let _turn = folder.coordinator.queue.lock().await;
    let current = session_of(folder, id)?;
    let trimmed = js_trim(name);
    if !(1..=SESSION_NAME_MAX).contains(&trimmed.encode_utf16().count()) {
        return Err(Failure::new(
            "session_name_invalid",
            format!("Tên phiên phải từ 1 đến {SESSION_NAME_MAX} ký tự."),
        ));
    }
    if trimmed == current.name {
        return Ok(());
    }
    let mut value = to_json(&current);
    value["name"] = json!(trimmed);
    commit(folder, vec![put("session", id, value)?])
}

/// `patchMovesASelection`: whether a profile moves a model or a thinking level.
fn moves_a_selection(folder: &Folder, profiles: &Map<String, Value>) -> bool {
    let current = to_json(&folder.store().state().settings.role_profiles);
    profiles.values().any(|profile| {
        let role = profile.get("role").and_then(Value::as_str).unwrap_or("");
        let existing = &current[role];
        existing.is_null()
            || profile.get("requestedModel") != existing.get("requestedModel")
            || profile.get("thinking") != existing.get("thinking")
    })
}

fn role_policy_refused(role: &str) -> Failure {
    Failure::new(
        "invalid_role_profile",
        format!("The {role} profile violates its fixed role policy."),
    )
}

/// `validateSettingsPatch` against the settings now; the validated profiles as Node stores them.
fn validate_profiles(
    folder: &Folder,
    profiles: &Map<String, Value>,
    catalog: &[Value],
) -> Result<Map<String, Value>, Failure> {
    let mut keys: Vec<&str> = profiles.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let mut required: Vec<&str> = ROLE_POLICIES.iter().map(|(role, _)| *role).collect();
    required.sort_unstable();
    if keys != required {
        return Err(Failure::new(
            "invalid_role_profiles",
            "Mỗi vai trò công ty đều cần một hồ sơ, và không được phép có vai trò nào khác.",
        ));
    }
    let current = to_json(&folder.store().state().settings.role_profiles);
    let mut validated = Map::new();
    for (role, policy) in ROLE_POLICIES {
        let profile = &profiles[role];
        let existing = &current[role];
        if profile.get("role").and_then(Value::as_str) != Some(role)
            || profile.get("toolsPolicy").and_then(Value::as_str) != Some(policy)
        {
            return Err(role_policy_refused(role));
        }
        if existing.is_null()
            || profile.get("workflowFingerprint") != existing.get("workflowFingerprint")
        {
            return Err(Failure::new(
                "invalid_role_profile",
                format!("The {role} profile cannot replace its workflow fingerprint."),
            ));
        }
        let model = profile
            .get("requestedModel")
            .and_then(Value::as_str)
            .unwrap_or("");
        let selected = catalog
            .iter()
            .find(|e| e.get("id").and_then(Value::as_str) == Some(model));
        let changed = profile.get("requestedModel") != existing.get("requestedModel")
            || profile.get("thinking") != existing.get("thinking");
        let credentials =
            selected.is_some_and(|e| e.get("credentialsConfigured") == Some(&Value::Bool(true)));
        if changed && !credentials {
            return Err(Failure::new(
                "model_unavailable",
                format!("Model {model} is not available with configured credentials."),
            ));
        }
        let thinking = profile.get("thinking").cloned().unwrap_or(Value::Null);
        let offers = selected
            .and_then(|e| e.get("thinking"))
            .and_then(Value::as_array)
            .is_some_and(|levels| levels.contains(&thinking));
        if changed && !offers {
            return Err(Failure::new(
                "thinking_unavailable",
                format!(
                    "{} thinking is unavailable for {model}.",
                    thinking.as_str().unwrap_or("")
                ),
            ));
        }
        // The typed profile is what the state holds; a profile it cannot hold breaks the policy.
        let typed: pa_protocol::messages::RoleProfile =
            serde_json::from_value(profile.clone()).map_err(|_| role_policy_refused(role))?;
        validated.insert(role.to_owned(), to_json(&typed));
    }
    Ok(validated)
}

/// `updateSettings`: the catalogue is read (only when a selection moves) before the queue is
/// taken; validation and the commit own the queue. `onSettingsUpdated` re-profiles live runs and
/// asks for a dispatch pass: no run and no scheduler run under this engine yet.
///
/// # Errors
/// The catalogue's failure, `invalid_role_profiles`, `invalid_role_profile`, `model_unavailable`,
/// `thinking_unavailable`, the commit's failure.
pub async fn update_settings<F, Fut>(
    folder: &Folder,
    profiles: &Map<String, Value>,
    catalog: F,
) -> Result<(), Failure>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Value>, Failure>>,
{
    let entries = if moves_a_selection(folder, profiles) {
        catalog().await?
    } else {
        Vec::new()
    };
    let _turn = folder.coordinator.queue.lock().await;
    let validated = validate_profiles(folder, profiles, &entries)?;
    let mut settings = to_json(&folder.store().state().settings);
    settings["roleProfiles"] = Value::Object(validated);
    commit(folder, vec![put("settings", "settings", settings)?])
}

/// `answerQuestion`: the answer is journaled under the queue, then `onQuestionAnswered` tells the
/// question's live run with the queue released (its follow-up turn commits on its own).
///
/// # Errors
/// `question_not_found`, `invalid_answer`, the engine's refusals, the commit's failure, the
/// follow-up turn's failure.
pub async fn answer_question(
    folder: &Folder,
    dist_dir: &Path,
    answer: &Map<String, Value>,
) -> Result<(), Failure> {
    let answered = record_answer(folder, answer).await?;
    let empty = Map::new();
    let answers = answer
        .get("answers")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    crate::company::live::on_question_answered(folder, dist_dir, &answered, answers).await
}

pub(crate) async fn record_answer(
    folder: &Folder,
    answer: &Map<String, Value>,
) -> Result<pa_protocol::messages::Question, Failure> {
    let _turn = folder.coordinator.queue.lock().await;
    let id = answer
        .get("questionId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !folder.store().state().questions.contains_key(id) {
        return Err(Failure::new(
            "question_not_found",
            format!("Unknown question: {id}"),
        ));
    }
    let input: QuestionAnswerInput = serde_json::from_value(Value::Object(answer.clone()))
        .map_err(|_| Failure::new("invalid_answer", "Cần có payload trả lời."))?;
    let event = {
        let store = folder.store();
        let new_event = EngineEvent {
            id: CsprngIds.next_id(),
        };
        answer_transition(store.state(), &input, &now(), &new_event)?
    };
    let event = event.events.into_iter().next().ok_or_else(|| {
        Failure::new(
            "question_answer_failed",
            "Chuyển trạng thái câu trả lời không tạo ra sự kiện nào.",
        )
    })?;
    commit_event(folder, &event)?;
    let record = folder
        .store()
        .state()
        .questions
        .get(&input.question_id)
        .cloned();
    record.ok_or_else(|| {
        Failure::new(
            "question_answer_failed",
            "Câu hỏi đã trả lời biến mất sau khi commit.",
        )
    })
}

/// `decideContract` + `onContractDecision`. A rejection is final; an approval is durable first,
/// then (with the queue released) asks the scheduler to start the Contract's runnable work on
/// runs started from `dist_dir`.
///
/// # Errors
/// `contract_not_found`, `company_revision_conflict`, `contract_not_awaiting_approval`,
/// `contract_invalid`, `contract_approval_failed`, the commit's failure.
pub async fn decide_contract(
    folder: &Folder,
    dist_dir: &Path,
    id: &str,
    revision: f64,
    decision: &str,
    note: Option<&str>,
) -> Result<(), Failure> {
    let turn = folder.coordinator.queue.lock().await;
    let contract = folder.store().state().contracts.get(id).cloned();
    let contract = contract
        .ok_or_else(|| Failure::new("contract_not_found", format!("Unknown Contract: {id}")))?;
    if !same_number(contract.revision, revision) {
        return Err(Failure::new(
            "company_revision_conflict",
            format!(
                "Contract {} is at revision {}, not {}.",
                contract.code,
                contract.revision,
                js_number(revision)
            ),
        ));
    }
    if decision == "approve" {
        let result = {
            let store = folder.store();
            approve_contract(store.state(), id, contract.revision, &now(), &mut CsprngIds)?
        };
        let event = result.events.into_iter().next().ok_or_else(|| {
            Failure::new(
                "contract_approval_failed",
                "Duyệt không tạo ra sự kiện nào.",
            )
        })?;
        commit_event(folder, &event)?;
        drop(turn);
        // Approval is what releases work, so it schedules.
        folder.runs.request_dispatch(Some(dist_dir));
        return Ok(());
    }
    let status = wire(&contract.status);
    if status != "awaiting_approval" {
        return Err(Failure::new(
            "contract_not_awaiting_approval",
            format!(
                "Contract {} is {status}, not awaiting approval.",
                contract.code
            ),
        ));
    }
    let mut value = to_json(&contract);
    value["status"] = json!("cancelled");
    if let Some(note) = note.filter(|n| !n.is_empty()) {
        let mut decisions = contract.decisions.clone();
        decisions.push(note.to_owned());
        value["decisions"] = json!(decisions);
    }
    commit(folder, vec![put("contract", id, value)?])
}

fn statuses(list: &[&str], status: &str) -> bool {
    list.contains(&status)
}

/// `assertDeletable`.
fn assert_deletable(
    folder: &Folder,
    session: &CompanySession,
    allow_running: bool,
) -> Result<(), Failure> {
    let store = folder.store();
    let state = store.state();
    let status = wire(&session.status);
    let code = &session.code;
    if !allow_running
        && statuses(
            &["starting", "busy", "waiting_input", "pausing", "stopping"],
            &status,
        )
    {
        return Err(Failure::new(
            "session_running",
            format!("Phiên {code} đang chạy lượt; hãy dừng lượt trước khi xoá."),
        ));
    }
    let task = session
        .active_task_id
        .as_ref()
        .and_then(|id| state.tasks.get(id));
    if task.is_some_and(|t| !statuses(&["done", "failed", "cancelled"], &wire(&t.status))) {
        return Err(Failure::new(
            "session_holds_task",
            format!(
                "Phiên {code} còn giữ một việc chưa xong; hãy hoàn tất hoặc huỷ việc đó trước."
            ),
        ));
    }
    if state
        .attempts
        .values()
        .any(|a| a.session_id == session.id && wire(&a.status) == "running")
    {
        return Err(Failure::new(
            "session_holds_task",
            format!("Phiên {code} đang chạy một lượt làm việc; hãy dừng lượt đó trước."),
        ));
    }
    if state
        .questions
        .values()
        .any(|q| q.session_id == session.id && wire(&q.status) == "pending")
    {
        return Err(Failure::new(
            "session_holds_question",
            format!(
                "Phiên {code} đang chờ trả lời một câu hỏi; hãy trả lời hoặc từ chối câu hỏi đó trước."
            ),
        ));
    }
    let in_open_contract = state.contracts.values().any(|c| {
        !statuses(&["completed", "cancelled"], &wire(&c.status))
            && c.prompt_ids.iter().any(|p| {
                state
                    .prompts
                    .get(p)
                    .and_then(|p| p.target_session_id.as_deref())
                    == Some(session.id.as_str())
            })
    });
    if in_open_contract {
        return Err(Failure::new(
            "session_in_contract",
            format!("Phiên {code} đang nằm trong một Contract chưa đóng."),
        ));
    }
    Ok(())
}

fn io_failed(what: &str, error: &dyn std::fmt::Display) -> Failure {
    Failure::new("company_command_failed", format!("{what}: {error}"))
}

/// The runtime's `deleteSession` with no live run: the OMP file (only inside an OMP or company
/// sessions root), the board log and the session's own directory. The removals run on the
/// blocking pool: a large session directory never holds an async worker.
async fn erase_session(
    folder: &Folder,
    home: &Path,
    id: &str,
    session: Option<&CompanySession>,
) -> Result<(), Failure> {
    if !is_session_log_id(id) {
        return Err(Failure::new(
            "session_not_found",
            format!("Mã phiên không hợp lệ: {id}"),
        ));
    }
    let namespace = PathBuf::from(folder.namespace_dir());
    let sessions_dir = namespace.join("sessions");
    let native_file = session.and_then(|s| s.native_session_path.clone());
    let roots = native_file.as_ref().map(|_| {
        let (coding_agent_dir, config_dir) = (
            std::env::var("PI_CODING_AGENT_DIR").ok(),
            std::env::var("PI_CONFIG_DIR").ok(),
        );
        let env = OmpEnv {
            coding_agent_dir: coding_agent_dir.as_deref(),
            config_dir: config_dir.as_deref(),
        };
        [omp_sessions_root(&env, home), sessions_dir.clone()]
    });
    let id = id.to_owned();
    let erase = move || {
        if let (Some(file), Some(roots)) = (native_file, roots) {
            remove_session_file_within(&OsFs, Path::new(&file), &roots)
                .map_err(|e| io_failed("remove the OMP session file", &e))?;
        }
        remove_session_log(&OsFs, &session_log_directory(&namespace), &id)
            .map_err(|e| io_failed("remove the session log", &format!("{e:?}")))?;
        match std::fs::remove_dir_all(sessions_dir.join(&id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(io_failed("remove the session directory", &e))
            }
            _ => Ok(()),
        }
    };
    tokio::task::spawn_blocking(erase)
        .await
        .map_err(|e| io_failed("erase the session", &e))?
}

fn transition_action(action: &str) -> Option<TransitionAction> {
    match action {
        "pause" => Some(TransitionAction::Pause),
        "resume" => Some(TransitionAction::Resume),
        "kill" => Some(TransitionAction::Kill),
        "restart" => Some(TransitionAction::Restart),
        "archive" => Some(TransitionAction::Archive),
        _ => None,
    }
}

/// `assertActionAvailable`, `assertArchivable` and `assertReopenable`.
fn assert_control_allowed(
    folder: &Folder,
    session: &CompanySession,
    action: &str,
) -> Result<(), Failure> {
    let status = wire(&session.status);
    let available: &[&str] = match action {
        "pause" => &["starting", "idle", "busy", "waiting_input"],
        "resume" => &["paused", "parked"],
        "kill" => &[
            "starting",
            "idle",
            "busy",
            "waiting_input",
            "pausing",
            "stopping",
            "crashed",
        ],
        "restart" => &[
            "starting",
            "idle",
            "busy",
            "waiting_input",
            "pausing",
            "stopping",
            "paused",
            "parked",
            "stopped",
            "crashed",
        ],
        _ => &["parked"],
    };
    if !available.contains(&status.as_str()) {
        return Err(Failure::new(
            "invalid_session_transition",
            format!("Cannot {action} a {status} session."),
        ));
    }
    if action == "archive" {
        // No terminal is attached under this engine (no live run has one).
        if status != "parked"
            || session
                .active_task_id
                .as_deref()
                .is_some_and(|t| !t.is_empty())
        {
            return Err(Failure::new(
                "session_not_archivable",
                "Chỉ phiên đang đậu, không có công việc đang chạy hay kết nối terminal, mới có thể được lưu trữ.",
            ));
        }
        let asked = folder
            .store()
            .state()
            .questions
            .values()
            .any(|q| q.session_id == session.id && wire(&q.status) == "pending");
        if asked {
            return Err(Failure::new(
                "session_not_archivable",
                "Một phiên đang có câu hỏi chờ trả lời không thể được lưu trữ.",
            ));
        }
    }
    let reopen = action == "resume" || action == "restart";
    if reopen
        && wire(&session.role) == "chat"
        && session.native_session_path.is_none()
        && statuses(&["parked", "stopped", "crashed"], &status)
    {
        return Err(Failure::new(
            "session_reopen_refused",
            CHAT_REOPEN_WITHOUT_FILE,
        ));
    }
    Ok(())
}

/// `interruptedRunChanges`.
fn interrupted_run_changes(
    folder: &Folder,
    session: &CompanySession,
    action: &str,
) -> Result<Vec<CompanyChange>, Failure> {
    let reason = if action == "restart" {
        "Phiên đã được khởi động lại bởi người dùng."
    } else {
        "Phiên đã bị dừng bởi người dùng."
    };
    let at = now();
    let store = folder.store();
    let state = store.state();
    let mut changes = Vec::new();
    let of_this_run = |id: &str, epoch: i64| id == session.id && epoch == session.run_epoch;
    for attempt in state.attempts.values() {
        if !of_this_run(&attempt.session_id, attempt.run_epoch)
            || wire(&attempt.status) != "running"
        {
            continue;
        }
        let mut value = to_json(attempt);
        value["status"] = json!("interrupted");
        value["endedAt"] = json!(at);
        value["error"] = json!(reason);
        changes.push(put("attempt", &attempt.id, value)?);
    }
    for question in state.questions.values() {
        if !of_this_run(&question.session_id, question.run_epoch)
            || wire(&question.status) != "pending"
        {
            continue;
        }
        let mut value = to_json(question);
        value["status"] = json!("cancelled");
        changes.push(put("question", &question.id, value)?);
    }
    let task = session
        .active_task_id
        .as_ref()
        .filter(|t| !t.is_empty())
        .and_then(|id| state.tasks.get(id));
    if let Some(task) =
        task.filter(|t| !statuses(&["done", "failed", "cancelled"], &wire(&t.status)))
    {
        let mut value = to_json(task);
        value["status"] = json!(if action == "restart" {
            "ready"
        } else {
            "failed"
        });
        let route = [task.route_reason.as_str(), reason]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        value["routeReason"] = json!(route);
        changes.push(put("task", &task.id, value)?);
    }
    Ok(changes)
}

/// `assertControlResult`.
fn assert_control_result(action: &str, status: &str) -> Result<(), Failure> {
    let allowed: &[&str] = match action {
        "pause" => &["pausing", "paused"],
        "resume" | "restart" => &["starting", "idle", "busy", "waiting_input"],
        "kill" => &["stopped"],
        _ => &["archived"],
    };
    if allowed.contains(&status) {
        return Ok(());
    }
    Err(Failure::new(
        "session_control_result_invalid",
        format!(
            "Hành động {} trả về trạng thái {} không hợp lệ.",
            label(&ACTION_LABELS, action),
            label(&STATUS_LABELS, status)
        ),
    ))
}

/// `controlSession` with the runtime's effects (`companyRuntime.ts` 2292-2400): a live run is
/// aborted, stopped or restarted, a chat session with no run reopens its OMP file, and without a
/// live run the answer is the record's own status. A live run pauses cooperatively (aborted, then
/// given the supervisor's quiescence deadline) and resumes on its own process
/// ([`crate::company::live`]).
///
/// The runtime acts on the run of the epoch the command named: Node hands it the epoch the
/// transition already bumped, so a live kill or restart never matched its run there.
///
/// # Errors
/// Node's refusals for the action, the run's and the commit's failure.
pub async fn control_session(
    folder: &Folder,
    home: &Path,
    dist_dir: &Path,
    id: &str,
    action: &str,
    run_epoch: f64,
) -> Result<(), Failure> {
    let _turn = folder.coordinator.queue.lock().await;
    let current = session_of(folder, id)?;
    if !same_number(current.run_epoch, run_epoch) {
        return Err(Failure::new(
            "stale_run_epoch",
            format!(
                "Session {} is at epoch {}, not {}.",
                current.code,
                current.run_epoch,
                js_number(run_epoch)
            ),
        ));
    }
    let live = folder.runs.live(id, current.run_epoch);
    if action == "delete" {
        assert_deletable(folder, &current, false)?;
        if let Some(run) = folder.runs.of(id) {
            folder.runs.stop(folder, &run).await;
        }
        erase_session(folder, home, id, Some(&current)).await?;
        return commit(folder, vec![change("session", "remove", id, None)?]);
    }
    if action == "interrupt" {
        return interrupt(folder, &current, live).await;
    }
    let transition = transition_action(action).ok_or_else(|| {
        Failure::new(
            "invalid_session_control",
            "Cần có id phiên, run epoch và hành động.",
        )
    })?;
    assert_control_allowed(folder, &current, action)?;
    let result = {
        let store = folder.store();
        let new_event = EngineEvent {
            id: CsprngIds.next_id(),
        };
        control_transition(
            store.state(),
            id,
            transition,
            current.run_epoch,
            &now(),
            &new_event,
        )?
    };
    let mut event = result.events.into_iter().next().ok_or_else(|| {
        Failure::new(
            "session_control_failed",
            "Chuyển trạng thái phiên không tạo ra sự kiện nào.",
        )
    })?;
    if action == "archive" {
        if let Some(run) = &live {
            folder.runs.stop(folder, run).await;
        }
        log_state(
            folder,
            id,
            current.run_epoch,
            current.active_task_id.clone(),
            "Phiên đã được lưu trữ.",
        )
        .await;
        return commit_event(folder, &event);
    }
    if action == "restart" || action == "kill" {
        event
            .changes
            .extend(interrupted_run_changes(folder, &current, action)?);
    }
    commit_event(folder, &event)?;
    if action == "restart" || action == "kill" {
        // A command started under the old epoch may no longer report into it, so its run is
        // killed rather than left to finish into a dead attempt (companyCoordinatorRuntime.ts:1246-1248).
        folder.verifications.abort_session(id);
    }
    let transitioned = session_of(folder, id).map_err(|_| {
        Failure::new(
            "session_control_failed",
            "Phiên biến mất sau khi chuyển trạng thái.",
        )
    })?;
    let outcome = match live {
        Some(run) => live_control(folder, dist_dir, &transitioned, &run, action).await,
        None if wire(&current.role) == "chat" && (action == "resume" || action == "restart") => {
            reopen_chat(folder, dist_dir, &transitioned).await
        }
        // No live run: the runtime answers the record's own status.
        None => Ok(json!({ "status": wire(&transitioned.status) })),
    };
    apply_control(folder, action, &transitioned, outcome)
}

/// Journals what the runtime answered; a refused answer leaves the session `crashed` (not for a
/// pause), as Node does.
fn apply_control(
    folder: &Folder,
    action: &str,
    transitioned: &CompanySession,
    outcome: Result<Value, Failure>,
) -> Result<(), Failure> {
    let id = transitioned.id.as_str();
    let applied = outcome.and_then(|answer| {
        let status = answer["status"].as_str().unwrap_or_default().to_owned();
        assert_control_result(action, &status)?;
        let changed = status != wire(&transitioned.status)
            || answer.get("nativeSessionId").is_some()
            || answer.get("nativeSessionPath").is_some();
        if !changed {
            return Ok(());
        }
        let mut updated = to_json(transitioned);
        for (key, value) in answer.as_object().into_iter().flatten() {
            updated[key] = value.clone();
        }
        updated["lastUsedAt"] = json!(now());
        commit(folder, vec![put("session", id, updated)?])
    });
    if let Err(refused) = applied {
        if action != "pause" {
            let mut value = to_json(transitioned);
            value["status"] = json!("crashed");
            value["lastUsedAt"] = json!(now());
            commit(folder, vec![put("session", id, value)?])?;
        }
        return Err(refused);
    }
    Ok(())
}

/// `interruptSession`: Esc in omp; the native turn ends and the run-end path idles the session.
async fn interrupt(
    folder: &Folder,
    current: &CompanySession,
    live: Option<Arc<Run>>,
) -> Result<(), Failure> {
    if !statuses(&["busy", "waiting_input"], &wire(&current.status)) {
        return Err(Failure::new(
            "session_not_busy",
            format!("Phiên {} không có lượt đang chạy để dừng.", current.code),
        ));
    }
    // No live run to abort: Node answers with the record as it is.
    let Some(run) = live else {
        return Ok(());
    };
    run.bridge()?.abort().await.map_err(bridge_failure)?;
    log_state(
        folder,
        &current.id,
        current.run_epoch,
        current.active_task_id.clone(),
        "Lượt đang chạy đã được dừng theo yêu cầu của người dùng.",
    )
    .await;
    Ok(())
}

/// `startResult`.
fn start_result(run: &Run) -> Value {
    let mut answer = json!({ "status": "starting" });
    let (native_id, native_path) = run.native();
    if let Some(native_id) = native_id {
        answer["nativeSessionId"] = json!(native_id);
    }
    if let Some(native_path) = native_path {
        answer["nativeSessionPath"] = json!(native_path);
    }
    answer["effectiveModel"] = json!(run.effective_model());
    answer
}

/// The runtime's kill and restart of a live run (callers hold the queue, so nothing here
/// commits: the caller journals the answer).
async fn live_control(
    folder: &Folder,
    dist_dir: &Path,
    transitioned: &CompanySession,
    run: &Arc<Run>,
    action: &str,
) -> Result<Value, Failure> {
    let epoch = transitioned.run_epoch;
    let task = transitioned.active_task_id.clone();
    if action == "pause" {
        let answer = crate::company::live::pause(run).await?;
        let text = if answer["status"] == "paused" {
            "Phiên đã tạm dừng."
        } else {
            "Phiên đang tạm dừng."
        };
        log_state(folder, &transitioned.id, epoch, task, text).await;
        return Ok(answer);
    }
    if action == "resume" {
        let answer = crate::company::live::resume(run).await?;
        log_state(folder, &transitioned.id, epoch, task, "Phiên đã tiếp tục.").await;
        return Ok(answer);
    }
    folder.runs.stop(folder, run).await;
    if action == "kill" {
        log_state(
            folder,
            &transitioned.id,
            epoch,
            task,
            "Phiên đã dừng theo yêu cầu của người dùng.",
        )
        .await;
        return Ok(json!({ "status": "stopped" }));
    }
    let mut fresh = transitioned.clone();
    if let Some(native_id) = run.native().0 {
        fresh.native_session_id = Some(native_id);
    }
    let request_id = crate::discovery::random_uuid()
        .map_err(|e| Failure::new("company_command_failed", e.to_string()))?;
    let restarted = folder
        .runs
        .start(
            folder,
            StartRequest {
                session: &fresh,
                first_turn: Some(json!({ "requestId": request_id, "text": "You were restarted. Wait for the next instruction." })),
                persist: false,
                resume_file: None,
                dist_dir,
            },
        )
        .await?;
    log_state(
        folder,
        &transitioned.id,
        epoch,
        task,
        "Phiên đã được khởi động lại.",
    )
    .await;
    Ok(start_result(&restarted))
}

/// `reopenChatSession`: a parked, stopped or crashed chat session starts again on its OMP file
/// under the same record (callers hold the queue; nothing here commits).
async fn reopen_chat(
    folder: &Folder,
    dist_dir: &Path,
    session: &CompanySession,
) -> Result<Value, Failure> {
    let file = session
        .native_session_path
        .clone()
        .ok_or_else(|| Failure::new("session_reopen_refused", CHAT_REOPEN_WITHOUT_FILE))?;
    let reopened = folder
        .runs
        .start(
            folder,
            StartRequest {
                session,
                first_turn: None,
                persist: false,
                resume_file: Some(&file),
                dist_dir,
            },
        )
        .await?;
    log_state(
        folder,
        &session.id,
        session.run_epoch,
        session.active_task_id.clone(),
        "Phiên đã được mở lại từ file phiên OMP đã lưu.",
    )
    .await;
    Ok(start_result(&reopened))
}

/// `cancelPrompt`: the prompt goes, and with it the session it was routed to when that session
/// is not a chat and carries no other prompt (erased as a delete erases it; no run to stop here).
///
/// # Errors
/// `prompt_not_found`, `prompt_in_contract`, the session's delete refusals, the commit's failure.
pub async fn cancel_prompt(folder: &Folder, home: &Path, prompt_id: &str) -> Result<(), Failure> {
    let _turn = folder.coordinator.queue.lock().await;
    let (prompt, held, target, shared) = {
        let store = folder.store();
        let state = store.state();
        let prompt = state.prompts.get(prompt_id).cloned().ok_or_else(|| {
            Failure::new("prompt_not_found", format!("Unknown prompt: {prompt_id}"))
        })?;
        let held = state
            .contracts
            .values()
            .any(|c| c.prompt_ids.iter().any(|p| p == prompt_id));
        let target = prompt
            .target_session_id
            .as_ref()
            .and_then(|t| state.sessions.get(t))
            .cloned();
        let shared = target.as_ref().is_some_and(|t| {
            state
                .prompts
                .values()
                .any(|o| o.id != prompt_id && o.target_session_id.as_deref() == Some(t.id.as_str()))
        });
        (prompt, held, target, shared)
    };
    if held {
        return Err(Failure::new(
            "prompt_in_contract",
            "Prompt này đã nằm trong một Contract nên không thể rút lại.",
        ));
    }
    let mut changes = vec![change("prompt", "remove", &prompt.id, None)?];
    if let Some(target) = target.filter(|t| wire(&t.role) != "chat" && !shared) {
        assert_deletable(folder, &target, true)?;
        if let Some(run) = folder.runs.of(&target.id) {
            folder.runs.stop(folder, &run).await;
        }
        erase_session(folder, home, &target.id, Some(&target)).await?;
        changes.push(change("session", "remove", &target.id, None)?);
    }
    commit(folder, changes)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    use super::*;

    const S1: &str = "11111111-1111-4111-8111-111111111111";
    const S2: &str = "22222222-2222-4222-8222-222222222222";

    struct Fixture {
        folder: Folder,
        home: PathBuf,
        sent: Arc<Mutex<Vec<Value>>>,
    }

    impl Fixture {
        fn sent_types(&self) -> Vec<String> {
            self.sent
                .lock()
                .expect("sent")
                .iter()
                .map(|m| m["type"].as_str().unwrap_or("").to_owned())
                .collect()
        }

        fn state(&self) -> Value {
            serde_json::to_value(self.folder.store().state()).expect("state")
        }

        fn session(&self, id: &str) -> Value {
            self.state()["sessions"][id].clone()
        }
    }

    fn open(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("pa-coord-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, workspace) = (root.join("home"), root.join("ws"));
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&workspace).expect("workspace");
        let folder = Folder::open(&home, &workspace.to_string_lossy()).expect("open");
        let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen = Arc::clone(&sent);
        folder.coordinator.set_sink(Arc::new(move |m: &Value| {
            seen.lock().expect("sent").push(m.clone());
        }));
        Fixture { folder, home, sent }
    }

    fn session(id: &str, role: &str, status: &str) -> Value {
        json!({
            "id": id, "code": "S1", "name": "Phiên chat S1", "role": role,
            "workstreamId": format!("ws-{id}"), "workspaceKey": "k", "requestedModel": "m",
            "runEpoch": 1, "status": status, "lastUsedAt": "2026-01-01T00:00:00.000Z"
        })
    }

    fn put(entity: &str, id: &str, value: &Value) -> Value {
        json!({ "entity": entity, "op": "put", "id": id, "value": value })
    }

    fn seed(f: &Fixture, changes: Vec<Value>) {
        let changes = changes
            .into_iter()
            .map(|c| serde_json::from_value(c).expect("change"))
            .collect();
        commit(&f.folder, changes).expect("seed");
        f.sent.lock().expect("sent").clear();
    }

    fn question(id: &str, session_id: &str) -> Value {
        json!({
            "id": id, "sessionId": session_id, "runEpoch": 1, "kind": "clarification",
            "title": "Q", "questions": [], "status": "pending",
            "createdAt": "2026-01-01T00:00:00.000Z"
        })
    }

    fn contract(id: &str, status: &str) -> Value {
        json!({
            "id": id, "code": "PA-C0001", "revision": 2, "promptIds": [], "requirements": [],
            "phases": [], "tasks": [], "assumptions": [], "decisions": ["d0"],
            "acceptance": [], "status": status
        })
    }

    // TC-COORD-RENAME-01 (companyCoordinatorRuntime.ts:1564-1581)
    #[tokio::test]
    async fn a_rename_commits_the_trimmed_name_once_and_tells_the_board() {
        let f = open("rename");
        seed(&f, vec![put("session", S1, &session(S1, "chat", "idle"))]);
        rename(&f.folder, S1, "  Mới  ").await.expect("rename");
        assert_eq!(f.session(S1)["name"], "Mới");
        assert_eq!(f.sent_types(), ["companyStateChanged"]);
        rename(&f.folder, S1, "Mới").await.expect("same name");
        assert_eq!(f.sent_types().len(), 1, "an unchanged name commits nothing");
        let unknown = rename(&f.folder, S2, "x").await.expect_err("unknown");
        assert_eq!(unknown.code, "session_not_found");
        let long = rename(&f.folder, S1, &"a".repeat(61))
            .await
            .expect_err("long");
        assert_eq!(long.code, "session_name_invalid");
    }

    fn profiles(f: &Fixture) -> serde_json::Map<String, Value> {
        f.state()["settings"]["roleProfiles"]
            .as_object()
            .expect("profiles")
            .clone()
    }

    // TC-COORD-SETTINGS-01 (companyCoordinatorRuntime.ts:1583-1623, 1755-1802)
    #[tokio::test]
    async fn settings_validate_against_the_fixed_roles_and_the_catalog() {
        let f = open("settings");
        let no_catalog = || async { Err(Failure::new("catalog_read", "not expected")) };
        let empty = serde_json::Map::new();
        let refused = update_settings(&f.folder, &empty, no_catalog)
            .await
            .expect_err("keys");
        assert_eq!(refused.code, "invalid_role_profiles");

        let mut moved = profiles(&f);
        moved["worker"]["workflowFingerprint"] = json!("other");
        let refused = update_settings(&f.folder, &moved, no_catalog)
            .await
            .expect_err("fp");
        assert_eq!(refused.code, "invalid_role_profile");

        let same = profiles(&f);
        update_settings(&f.folder, &same, no_catalog)
            .await
            .expect("unchanged needs no catalog");
        assert_eq!(f.sent_types(), ["companyStateChanged"]);

        let mut model = profiles(&f);
        model["qa"]["requestedModel"] = json!("p/new");
        let refused = update_settings(&f.folder, &model, || async { Ok(vec![]) })
            .await
            .expect_err("unknown model");
        assert_eq!(refused.code, "model_unavailable");
        let thinking = model["qa"]["thinking"].clone();
        let entry = json!({ "id": "p/new", "credentialsConfigured": true, "thinking": [thinking] });
        update_settings(&f.folder, &model, || async move { Ok(vec![entry]) })
            .await
            .expect("catalogued model");
        assert_eq!(
            f.state()["settings"]["roleProfiles"]["qa"]["requestedModel"],
            "p/new"
        );
    }

    // TC-COORD-ANSWER-01 (companyCoordinatorRuntime.ts:1150-1177; no live run: onQuestionAnswered returns)
    #[tokio::test]
    async fn an_answer_is_journaled_and_a_second_one_is_refused() {
        let f = open("answer");
        seed(
            &f,
            vec![
                put("session", S1, &session(S1, "director", "waiting_input")),
                put("question", "q1", &question("q1", S1)),
            ],
        );
        let answer = json!({ "requestId": "r", "questionId": "q1", "runEpoch": 1, "answers": {} });
        answer_question(
            &f.folder,
            Path::new(""),
            answer.as_object().expect("answer"),
        )
        .await
        .expect("answer");
        assert_eq!(f.state()["questions"]["q1"]["status"], "answered");
        let again = answer_question(
            &f.folder,
            Path::new(""),
            answer.as_object().expect("answer"),
        )
        .await
        .expect_err("second");
        assert_eq!(again.code, "question_not_pending");
    }

    // TC-COORD-CONTRACT-01 (companyCoordinatorRuntime.ts:602-649)
    #[tokio::test]
    async fn a_rejection_cancels_the_contract_and_an_approval_is_durable() {
        let f = open("contract");
        seed(
            &f,
            vec![
                put("contract", "c1", &contract("c1", "awaiting_approval")),
                put("contract", "c2", &contract("c2", "awaiting_approval")),
            ],
        );
        let dist = std::path::Path::new("");
        let stale = decide_contract(&f.folder, dist, "c1", 1.0, "reject", None)
            .await
            .expect_err("rev");
        assert_eq!(stale.code, "company_revision_conflict");
        decide_contract(&f.folder, dist, "c2", 2.0, "approve", None)
            .await
            .expect("approve");
        assert_eq!(f.state()["contracts"]["c2"]["status"], "approved");
        decide_contract(&f.folder, dist, "c1", 2.0, "reject", Some("no"))
            .await
            .expect("reject");
        let stored = &f.state()["contracts"]["c1"];
        assert_eq!(stored["status"], "cancelled");
        assert_eq!(stored["decisions"], json!(["d0", "no"]));
        let again = decide_contract(&f.folder, dist, "c1", 2.0, "reject", None)
            .await
            .expect_err("again");
        assert_eq!(again.code, "contract_not_awaiting_approval");
        let late = decide_contract(&f.folder, dist, "c1", 2.0, "approve", None)
            .await
            .expect_err("late");
        assert_eq!(
            late.code, "contract_not_awaiting_approval",
            "Node's checks answer first"
        );
    }

    // TC-COORD-CONTROL-01 (companyCoordinatorRuntime.ts:1179-1290, companyRuntime.ts:2343-2373)
    #[tokio::test]
    async fn controls_with_no_live_run_follow_node() {
        let f = open("control");
        let mut chat = session(S2, "chat", "parked");
        chat["nativeSessionPath"] = json!("C:/nowhere/s.jsonl");
        seed(
            &f,
            vec![
                put("session", S1, &session(S1, "worker", "idle")),
                put("session", S2, &chat),
            ],
        );
        let busy = control_session(&f.folder, &f.home, Path::new(""), S1, "interrupt", 1.0)
            .await
            .expect_err("i");
        assert_eq!(busy.code, "session_not_busy");
        let stale = control_session(&f.folder, &f.home, Path::new(""), S1, "pause", 2.0)
            .await
            .expect_err("e");
        assert_eq!(stale.code, "stale_run_epoch");
        control_session(&f.folder, &f.home, Path::new(""), S1, "pause", 1.0)
            .await
            .expect("pause");
        assert_eq!(f.session(S1)["status"], "pausing");
        control_session(&f.folder, &f.home, Path::new(""), S2, "archive", 1.0)
            .await
            .expect("archive");
        assert_eq!(f.session(S2)["status"], "archived");
        let log = pa_domain::company::session_log::session_log_directory(
            f.folder.store().namespace_dir(),
        )
        .join(format!("{S2}.jsonl"));
        let text = std::fs::read_to_string(&log).expect("archive log");
        assert!(text.contains("Phiên đã được lưu trữ."), "{text}");
        assert!(f.sent_types().contains(&"companySessionLog".to_owned()));
        control_session(&f.folder, &f.home, Path::new(""), S2, "delete", 1.0)
            .await
            .expect("delete");
        assert!(f.session(S2).is_null());
        assert!(!log.exists(), "the board log goes with the session");
    }

    // TC-COORD-CONTROL-02: kill with no live run is recorded crashed and refused (Node: assertControlResult)
    #[tokio::test]
    async fn a_kill_with_no_process_is_recorded_crashed() {
        let f = open("kill");
        seed(
            &f,
            vec![put("session", S1, &session(S1, "worker", "crashed"))],
        );
        let refused = control_session(&f.folder, &f.home, Path::new(""), S1, "kill", 1.0)
            .await
            .expect_err("k");
        assert_eq!(refused.code, "session_control_result_invalid");
        let stored = f.session(S1);
        assert_eq!(stored["status"], "crashed");
        assert_eq!(
            stored["runEpoch"], 2,
            "the kill moved the epoch before the runtime answered"
        );
    }

    // TC-COORD-CANCEL-01 (companyCoordinatorRuntime.ts:1297-1330)
    #[tokio::test]
    async fn a_cancelled_prompt_takes_its_unshared_non_chat_session_along() {
        let f = open("cancel");
        let prompt = json!({
            "id": "p1", "rawTextArtifactId": "a", "preview": "x", "createdAt": "t",
            "fragments": [], "attachments": [], "targetSessionId": S1
        });
        seed(
            &f,
            vec![
                put("session", S1, &session(S1, "director", "idle")),
                put("prompt", "p1", &prompt),
            ],
        );
        cancel_prompt(&f.folder, &f.home, "p1")
            .await
            .expect("cancel");
        assert!(f.state()["prompts"]["p1"].is_null());
        assert!(f.session(S1).is_null());
    }

    // TC-COORD-RECOVER-01 (companyRuntime.ts:3510-3525, 3648-3683)
    #[tokio::test]
    async fn recovery_records_what_a_dead_board_left_running() {
        let f = open("recover");
        seed(
            &f,
            vec![
                put("session", S1, &session(S1, "worker", "busy")),
                put("session", S2, &session(S2, "chat", "parked")),
                put("question", "q1", &question("q1", S1)),
            ],
        );
        recover(&f.folder);
        assert_eq!(f.session(S1)["status"], "crashed");
        assert_eq!(f.session(S2)["status"], "parked");
        assert_eq!(f.state()["questions"]["q1"]["status"], "cancelled");
        assert!(f.sent_types().contains(&"companyStateChanged".to_owned()));
        let revision = f.state()["revision"].clone();
        recover(&f.folder);
        assert_eq!(f.state()["revision"], revision, "nothing left to reconcile");
    }
}
