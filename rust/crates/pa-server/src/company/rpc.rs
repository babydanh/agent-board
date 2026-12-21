//! The extension's correlated requests for one run (`handleBridgeRpc`, `companyRuntime.ts`
//! 2539-2898): the native ask's question published, answered from the terminal, or withdrawn;
//! the tool gate (`authorizeTool`, the permission policy over the session's task, an approval
//! question bound to the exact call), the native child gate (`authorizeSubagent`, one lease of
//! the shared model-call budget per spawn key) and the company tools. A company tool this engine
//! does not serve yet is refused (a refusal is a denial, never a yes).
//!
//! Scope: one handler per run (per bridge); it holds only a weak handle to its folder.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, Weak};

use pa_domain::company::engine::{approved_commands_by_criterion, approved_verification_command};
use pa_domain::company::policy::{
    ApprovalBinding, JsonValue, PermissionDecision, ToolArgs, ToolCallRequest, action_digest,
    decide_tool_call,
};
use pa_domain::company::work_items::js::js_trim;
use pa_os::omp_bridge::{BoxFuture as BridgeFuture, RpcHandler, RpcOutcome};
use pa_protocol::messages::{
    CompanyRole, CompanySessionLogEntryKind, Question, QuestionKind, QuestionStatus,
    VerificationCommand,
};
use serde_json::{Map, Value, json};

use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::live::native_answers;
use crate::company::os_fs::OsFs;
use crate::company::runs::Run;
use crate::company::scheduler::MAX_MODEL_CALLS;

/// Pending questions one run may hold (Node has no cap): an extension that floods asks is
/// refused instead of growing the journal.
const MAX_PENDING_QUESTIONS: usize = 32;

/// Answers one run's requests against its folder.
pub(crate) struct RunRpc {
    pub(crate) folder: Weak<Folder>,
    pub(crate) session_id: String,
    pub(crate) run_epoch: i64,
}

fn stale(message: &str) -> Failure {
    Failure::new("stale_company_run_epoch", message)
}

impl RpcHandler for RunRpc {
    fn call(&self, request: String) -> BridgeFuture<RpcOutcome> {
        let (folder, session_id, run_epoch) =
            (self.folder.clone(), self.session_id.clone(), self.run_epoch);
        Box::pin(async move {
            let raw = request;
            let request: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            match handle(&folder, &session_id, run_epoch, &request, &raw).await {
                Ok(answer) => RpcOutcome::Answered(answer.to_string()),
                Err(error) => RpcOutcome::Refused {
                    message: error.message.unwrap_or_else(|| error.code.clone()),
                    code: error.code,
                },
            }
        })
    }
}

async fn handle(
    folder: &Weak<Folder>,
    session_id: &str,
    run_epoch: i64,
    request: &Value,
    raw: &str,
) -> Result<Value, Failure> {
    let not_ours = "The bridge frame belongs to a run this runtime does not own.";
    let ours = request["sessionId"].as_str() == Some(session_id)
        && request["runEpoch"].as_i64() == Some(run_epoch);
    let folder = folder
        .upgrade()
        .filter(|_| ours)
        .ok_or_else(|| stale(not_ours))?;
    let run = folder
        .runs
        .live(session_id, run_epoch)
        .ok_or_else(|| stale(not_ours))?;
    match request["method"].as_str().unwrap_or_default() {
        "authorize_tool" => authorize_tool(&folder, &run, request, raw),
        "authorize_subagent" => Ok(authorize_subagent(&folder, &run, request)),
        "publish_question" => publish(&folder, session_id, run_epoch, request).await,
        "answer_question" => answer(&folder, session_id, run_epoch, request).await,
        "cancel_question" => cancel(&folder, session_id, run_epoch, request).await,
        "company_tool" => company_tool(&folder, &run, request).await,
        method => Err(Failure::new(
            "company_rpc_unknown",
            format!("{method} is not a Company method."),
        )),
    }
}

/// `publishNativeQuestion`: the record is written before the dialog learns its id, so an
/// answer never arrives for a question that does not exist.
async fn publish(
    folder: &Folder,
    session_id: &str,
    run_epoch: i64,
    request: &Value,
) -> Result<Value, Failure> {
    let id = crate::discovery::random_uuid()
        .map_err(|e| Failure::new("company_command_failed", e.to_string()))?;
    let questions: Vec<Value> = request["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            let mut prompt = json!({ "id": entry["id"], "question": entry["question"], "options": entry["options"] });
            if entry["multi"] == json!(true) {
                prompt["multi"] = json!(true);
            }
            if !entry["recommended"].is_null() {
                prompt["recommended"] = entry["recommended"].clone();
            }
            prompt
        })
        .collect();
    let title = questions
        .first()
        .and_then(|q| q["question"].as_str())
        .unwrap_or("The native session needs an answer.")
        .to_owned();
    {
        let _turn = folder.coordinator.turn().await;
        let pending = folder
            .store()
            .state()
            .questions
            .values()
            .filter(|q| q.session_id == session_id && q.run_epoch == run_epoch)
            .filter(|q| q.status == QuestionStatus::Pending)
            .count();
        if pending >= MAX_PENDING_QUESTIONS {
            return Err(Failure::new(
                "company_question_limit",
                format!("This run already waits on {pending} questions."),
            ));
        }
        let task = folder
            .store()
            .state()
            .sessions
            .get(session_id)
            .and_then(|s| s.active_task_id.clone());
        let mut question = json!({
            "id": id, "sessionId": session_id, "runEpoch": run_epoch,
            "nativeToolCallId": request["toolCallId"], "kind": "clarification", "title": title,
            "questions": questions, "status": "pending", "createdAt": co::now(),
        });
        if let Some(task) = task {
            question["taskId"] = json!(task);
        }
        co::commit(folder, vec![co::put("question", &id, question)?])?;
    }
    let log = format!("Hỏi người dùng: {title}");
    folder.runs.log_entry(
        folder,
        session_id,
        run_epoch,
        CompanySessionLogEntryKind::Question,
        &log,
    );
    Ok(json!({ "questionId": id }))
}

/// The question a request names, checked against the run asking.
async fn question_of(
    folder: &Folder,
    session_id: &str,
    run_epoch: i64,
    request: &Value,
) -> Result<Option<Question>, Failure> {
    let id = request["questionId"].as_str().unwrap_or_default();
    let question = {
        let _turn = folder.coordinator.turn().await;
        folder.store().state().questions.get(id).cloned()
    };
    if question
        .as_ref()
        .is_some_and(|q| q.session_id != session_id || q.run_epoch != run_epoch)
    {
        return Err(stale(
            "That question belongs to a run this runtime no longer owns.",
        ));
    }
    Ok(question)
}

/// `answerNativeQuestion`: whoever writes first wins; a terminal answer is recorded without
/// going back to the dialog that gave it, and a late one learns the stored answer.
async fn answer(
    folder: &Folder,
    session_id: &str,
    run_epoch: i64,
    request: &Value,
) -> Result<Value, Failure> {
    let id = request["questionId"].as_str().unwrap_or_default();
    let question = question_of(folder, session_id, run_epoch, request)
        .await?
        .ok_or_else(|| Failure::new("question_not_found", format!("Unknown question: {id}")))?;
    // Only the run's own native ask is answered from its terminal; an approval it raised is
    // never released by the run itself.
    if question.kind != QuestionKind::Clarification || question.native_tool_call_id.is_none() {
        return Err(Failure::new(
            "question_not_native",
            "Only a native ask is answered from its own terminal.",
        ));
    }
    if question.status != QuestionStatus::Pending {
        let recorded = question
            .answer
            .as_ref()
            .and_then(|a| a.get("answers"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let answers = native_answers(&question, &recorded);
        return Ok(json!({ "status": "already_resolved", "answers": answers }));
    }
    co::record_answer(folder, &terminal_input(&question, request)).await?;
    folder.runs.log_entry(
        folder,
        session_id,
        run_epoch,
        CompanySessionLogEntryKind::Question,
        "Người dùng đã trả lời câu hỏi.",
    );
    Ok(json!({ "status": "recorded" }))
}

/// The terminal's labels as the board's answer to the first prompt.
fn terminal_input(question: &Question, request: &Value) -> Map<String, Value> {
    let first = question.questions.first();
    let options = first.map_or(&[][..], |p| p.options.as_slice());
    let selected: Vec<usize> = request["answer"]["selectedOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|label| {
            options
                .iter()
                .position(|o| label.as_str() == Some(o.label.as_str()))
                .unwrap_or(0)
        })
        .collect();
    let custom = request["answer"]["customInput"].as_str();
    let mut given = json!({ "selectedIndices": selected, "isOther": custom.is_some() });
    if let Some(text) = custom {
        given["text"] = json!(text);
    }
    let key = first.map_or("answer", |p| p.id.as_str());
    let mut input = json!({
        "requestId": request["id"], "questionId": question.id, "runEpoch": question.run_epoch,
        "answers": { key: given },
    });
    if let Some(digest) = &question.action_digest {
        input["actionDigest"] = json!(digest);
    }
    match input {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// `cancelNativeQuestion`: a dialog withdrawn unanswered cancels its question.
async fn cancel(
    folder: &Folder,
    session_id: &str,
    run_epoch: i64,
    request: &Value,
) -> Result<Value, Failure> {
    question_of(folder, session_id, run_epoch, request).await?;
    let id = request["questionId"].as_str().unwrap_or_default();
    let _turn = folder.coordinator.turn().await;
    let pending = folder.store().state().questions.get(id).cloned();
    if let Some(question) = pending.filter(|q| q.status == QuestionStatus::Pending) {
        let mut value = co::to_json(&question);
        value["status"] = json!("cancelled");
        value["resolvedAt"] = json!(co::now());
        co::commit(folder, vec![co::put("question", id, value)?])?;
    }
    Ok(json!({ "cancelled": true }))
}

/// JSON text of an ordered value (numbers as Rust prints an `f64`, which parses back to the same
/// double), so the call's arguments reach the policy in the order the extension wrote them.
fn write_json(value: &JsonValue, out: &mut String) {
    match value {
        JsonValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsonValue::Number(n) if n.is_finite() => {
            let _ = write!(out, "{n:?}");
        }
        JsonValue::Null | JsonValue::Number(_) => out.push_str("null"),
        JsonValue::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_default()),
        JsonValue::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        JsonValue::Object(members) => {
            out.push('{');
            for (index, (key, item)) in members.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push(':');
                write_json(item, out);
            }
            out.push('}');
        }
    }
}

/// The call's `input` in wire order (`serde_json::Value` would sort it and change the digest).
fn tool_args(raw: &str) -> Option<ToolArgs> {
    let JsonValue::Object(members) = serde_json::from_str::<JsonValue>(raw).ok()? else {
        return None;
    };
    let (_, input) = members.iter().find(|(key, _)| key == "input")?;
    let mut text = String::new();
    write_json(input, &mut text);
    ToolArgs::parse(&text).ok()
}

/// `approvedCommandsFor`: the commands this task's criteria are proven by.
fn approved_commands(folder: &Folder, task_id: Option<&str>) -> Vec<VerificationCommand> {
    let store = folder.store();
    let state = store.state();
    let Some(task) = task_id.and_then(|id| state.tasks.get(id)) else {
        return Vec::new();
    };
    approved_commands_by_criterion(state, task)
        .values()
        .flatten()
        .filter_map(|id| approved_verification_command(state, task, id))
        .map(|approved| approved.command)
        .collect()
}

fn pending_questions(folder: &Folder, session_id: &str, run_epoch: i64) -> usize {
    folder
        .store()
        .state()
        .questions
        .values()
        .filter(|q| q.session_id == session_id && q.run_epoch == run_epoch)
        .filter(|q| q.status == QuestionStatus::Pending)
        .count()
}

/// `authorizeTool`: the policy decides; a call that needs the user raises one approval
/// question bound to the exact call and is refused meanwhile. A native child is judged as a
/// read-only role with no scope.
fn authorize_tool(
    folder: &Arc<Folder>,
    run: &Arc<Run>,
    request: &Value,
    raw: &str,
) -> Result<Value, Failure> {
    let session = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .cloned();
    let session = session.ok_or_else(|| {
        Failure::new("company_session_unknown", "This run has no session record.")
    })?;
    let tool = request["toolName"].as_str().unwrap_or_default();
    // Arguments the policy cannot read are no arguments to approve: refused outright.
    let Some(args) = tool_args(raw) else {
        return Ok(
            json!({ "allow": false, "reason": "The tool call arguments could not be read." }),
        );
    };
    let from_child = request["agentKind"]
        .as_str()
        .is_some_and(|kind| kind != "main");
    let task_id = session.active_task_id.as_deref();
    let (scopes, approved) = if from_child {
        (Vec::new(), Vec::new())
    } else {
        let scopes = task_id
            .and_then(|id| {
                folder
                    .store()
                    .state()
                    .tasks
                    .get(id)
                    .map(|t| t.write_scopes.clone())
            })
            .unwrap_or_default();
        (scopes, approved_commands(folder, task_id))
    };
    let root = session.cwd.clone().unwrap_or_else(|| folder.path.clone());
    let decision = decide_tool_call(
        &OsFs,
        &ToolCallRequest {
            role: if from_child {
                CompanyRole::Judge
            } else {
                session.role
            },
            tool,
            args: &args,
            workspace_root: Path::new(&root),
            write_scopes: &scopes,
            approved_commands: &approved,
        },
    );
    Ok(match decision {
        PermissionDecision::Allow { reason } => json!({ "allow": true, "reason": reason }),
        PermissionDecision::Deny { reason } => json!({ "allow": false, "reason": reason }),
        PermissionDecision::Ask { reason } => {
            let waiting = raise_approval(folder, run, &session, request, &args, &reason);
            json!({ "allow": false, "reason": waiting })
        }
    })
}

/// `raiseApproval`: the question is keyed by the digest of the exact call (tool, arguments,
/// task, session, epoch), raised once per run, and written after the refusal is answered.
fn raise_approval(
    folder: &Arc<Folder>,
    run: &Arc<Run>,
    session: &pa_protocol::messages::CompanySession,
    request: &Value,
    args: &ToolArgs,
    reason: &str,
) -> String {
    let waiting = format!("Waiting for the user to answer: {reason}");
    let tool = request["toolName"].as_str().unwrap_or_default();
    let tool_call = request["toolCallId"].as_str().unwrap_or_default();
    let digest = action_digest(&ApprovalBinding {
        session_id: &run.session_id,
        task_id: session.active_task_id.as_deref().unwrap_or("none"),
        run_epoch: run.run_epoch,
        tool_call_id: tool_call,
        tool,
        args,
    });
    // One run may not flood the board with approvals (Node has no cap); a refusal stays a no.
    // Approvals still being written count too, so parallel calls cannot pass the cap together.
    let pending = pending_questions(folder, &run.session_id, run.run_epoch) + run.held_approvals();
    if pending >= MAX_PENDING_QUESTIONS {
        return format!("This run already waits on {pending} questions.");
    }
    if !run.hold_approval(&digest) {
        return waiting;
    }
    let id = format!("q_{}", &digest[..24]);
    let mut question = json!({
        "id": id, "sessionId": run.session_id, "runEpoch": run.run_epoch,
        "nativeToolCallId": tool_call, "kind": "approval", "title": format!("Duyệt {tool}"),
        "questions": [ { "id": "approve", "question": reason, "options": [
            { "label": "Duyệt một lần", "description": "Cho phép đúng lệnh gọi này trong đúng lần chạy này." },
            { "label": "Từ chối", "description": "Từ chối đúng lệnh gọi này." },
        ] } ],
        "actionDigest": digest, "status": "pending", "createdAt": co::now(),
    });
    if let Some(task) = &session.active_task_id {
        question["taskId"] = json!(task);
    }
    let (folder, run, log) = (
        Arc::clone(folder),
        Arc::clone(run),
        format!("Chờ người dùng duyệt {tool}: {reason}"),
    );
    tokio::spawn(async move {
        let committed = {
            let _turn = folder.coordinator.turn().await;
            co::put("question", &id, question).and_then(|c| co::commit(&folder, vec![c]))
        };
        match committed {
            Ok(()) => folder.runs.log_entry(
                &folder,
                &run.session_id,
                run.run_epoch,
                CompanySessionLogEntryKind::Question,
                &log,
            ),
            Err(error) => {
                run.release_approval(&digest);
                eprintln!(
                    "[Pixel Agents] an approval question was not recorded: {}",
                    error.code
                );
            }
        }
    });
    waiting
}

/// `authorizeSubagent`: only a task invocation, and only while the shared model-call budget
/// (live role runs, dispatched work, admitted children) has room; a repeated spawn key is the same
/// child and takes no second lease.
fn authorize_subagent(folder: &Folder, run: &Run, request: &Value) -> Value {
    let kind = request["invocationKind"].as_str().unwrap_or_default();
    if kind != "task" {
        return json!({ "allow": false, "reason": "Only task invocations are supported by a Company run; eval and any unrecognised invocation are refused." });
    }
    let key = request["spawnKey"].as_str().map_or_else(
        || {
            format!(
                "{}@{}:{kind}:{}",
                run.session_id,
                run.run_epoch,
                request["agent"].as_str().unwrap_or_default()
            )
        },
        str::to_owned,
    );
    match folder.runs.admit_child(&key, run, MAX_MODEL_CALLS) {
        Some(true) => {
            json!({ "allow": true, "reason": "This native child was already admitted under the shared model-call budget.", "note": key })
        }
        Some(false) => {
            json!({ "allow": true, "reason": "A read-only native child was admitted within the shared model-call budget.", "note": key })
        }
        None => {
            json!({ "allow": false, "reason": "No shared model-call capacity is free, so a native child spawn is refused." })
        }
    }
}

/// `assertKnownKeys`.
pub(crate) fn known_keys(payload: &Map<String, Value>, known: &[&str]) -> Result<(), Failure> {
    let unexpected: Vec<&str> = payload
        .keys()
        .map(String::as_str)
        .filter(|key| !known.contains(key))
        .collect();
    if unexpected.is_empty() {
        return Ok(());
    }
    Err(Failure::new(
        "company_payload_unknown_field",
        format!(
            "Refused an unrecognised payload field: {}.",
            unexpected.join(", ")
        ),
    ))
}

fn invalid(message: &str) -> Failure {
    Failure::new("company_payload_invalid", message)
}

/// `readString`: a string with something besides white space.
pub(crate) fn read_string<'a>(source: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    source
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !js_trim(s).is_empty())
}

/// `readRecordArray`: every element an object, or nothing.
pub(crate) fn read_records<'a>(
    source: &'a Map<String, Value>,
    key: &str,
) -> Option<Vec<&'a Map<String, Value>>> {
    source
        .get(key)?
        .as_array()?
        .iter()
        .map(Value::as_object)
        .collect()
}

/// `handleCompanyTool`.
async fn company_tool(
    folder: &Arc<Folder>,
    run: &Arc<Run>,
    request: &Value,
) -> Result<Value, Failure> {
    let empty = Map::new();
    let payload = request["payload"].as_object().unwrap_or(&empty);
    let tool = request["toolName"].as_str().unwrap_or_default();
    match tool {
        "company_ask_user" => ask_user(folder, run, payload).await,
        "company_submit_contract" => {
            crate::company::review::submit_contract(folder, run, payload).await
        }
        "company_architecture_review" => {
            crate::company::review::submit_architecture_review(folder, run, payload).await
        }
        "company_task_result" => {
            crate::company::results::submit_task_result(folder, run, payload).await
        }
        "company_qa_result" => {
            crate::company::results::submit_reviewer_result(folder, run, "qa", payload).await
        }
        "company_judge_result" => {
            crate::company::results::submit_reviewer_result(folder, run, "judge", payload).await
        }
        "company_verify" => {
            crate::company::verify::company_verify(folder, &run.session_id, run.run_epoch, payload)
                .await
        }
        "company_report" => crate::company::report::publish_report(folder, payload).await,
        _ => Err(Failure::new(
            "company_tool_unknown",
            format!("{tool} is not a Company tool."),
        )),
    }
}

/// `normalizeQuestionPrompt` + `normalizeQuestionOption`.
fn question_prompt(row: &Map<String, Value>) -> Result<Value, Failure> {
    let question = read_string(row, "question");
    let options = read_records(row, "options").filter(|o| !o.is_empty());
    let (Some(question), Some(options)) = (question, options) else {
        return Err(invalid("Each question needs text and at least one option."));
    };
    let options = options
        .into_iter()
        .map(|option| {
            let label = read_string(option, "label")
                .ok_or_else(|| invalid("Each option needs a label."))?;
            Ok(match read_string(option, "description") {
                Some(description) => json!({ "label": label, "description": description }),
                None => json!({ "label": label }),
            })
        })
        .collect::<Result<Vec<Value>, Failure>>()?;
    let id = match read_string(row, "id") {
        Some(id) => id.to_owned(),
        None => crate::discovery::random_uuid()
            .map_err(|e| Failure::new("company_command_failed", e.to_string()))?,
    };
    Ok(json!({ "id": id, "question": question, "options": options }))
}

/// `askUser`: a clarification the board answers, attributed to the run's active task.
async fn ask_user(
    folder: &Folder,
    run: &Run,
    payload: &Map<String, Value>,
) -> Result<Value, Failure> {
    known_keys(payload, &["title", "questions"])?;
    let title = read_string(payload, "title");
    let rows = read_records(payload, "questions").filter(|r| !r.is_empty());
    let (Some(title), Some(rows)) = (title, rows) else {
        return Err(invalid(
            "title and a non-empty questions array are required to ask the user.",
        ));
    };
    let questions = rows
        .into_iter()
        .map(question_prompt)
        .collect::<Result<Vec<Value>, Failure>>()?;
    let id = crate::discovery::random_uuid()
        .map_err(|e| Failure::new("company_command_failed", e.to_string()))?;
    let _turn = folder.coordinator.turn().await;
    let pending = pending_questions(folder, &run.session_id, run.run_epoch);
    if pending >= MAX_PENDING_QUESTIONS {
        return Err(Failure::new(
            "company_question_limit",
            format!("This run already waits on {pending} questions."),
        ));
    }
    let task = folder
        .store()
        .state()
        .sessions
        .get(&run.session_id)
        .and_then(|s| s.active_task_id.clone());
    let mut question = json!({
        "id": id, "sessionId": run.session_id, "runEpoch": run.run_epoch, "kind": "clarification",
        "title": title, "questions": questions, "status": "pending", "createdAt": co::now(),
    });
    if let Some(task) = task {
        question["taskId"] = json!(task);
    }
    co::commit(folder, vec![co::put("question", &id, question)?])?;
    Ok(json!({ "accepted": true, "questionId": id }))
}
