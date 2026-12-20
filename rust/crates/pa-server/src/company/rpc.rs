//! The extension's correlated requests for one run (`handleBridgeRpc`, `companyRuntime.ts`
//! 2539-2692): the native ask's question published, answered from the terminal, or withdrawn.
//! The tool and subagent gates and the company tools serve runs of the company roles, which this
//! engine does not start yet, so they stay refused (a refusal is a denial, never a yes).
//!
//! Scope: one handler per run (per bridge); it holds only a weak handle to its folder.

use std::sync::Weak;

use pa_os::omp_bridge::{BoxFuture as BridgeFuture, RpcHandler, RpcOutcome};
use pa_protocol::messages::{CompanySessionLogEntryKind, Question, QuestionKind, QuestionStatus};
use serde_json::{Map, Value, json};

use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::live::native_answers;
use crate::ingress::{PENDING_CODE, PENDING_REASON};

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
            let request: Value = serde_json::from_str(&request).unwrap_or(Value::Null);
            match handle(&folder, &session_id, run_epoch, &request).await {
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
) -> Result<Value, Failure> {
    let not_ours = "The bridge frame belongs to a run this runtime does not own.";
    let ours = request["sessionId"].as_str() == Some(session_id)
        && request["runEpoch"].as_i64() == Some(run_epoch);
    let folder = folder
        .upgrade()
        .filter(|_| ours)
        .ok_or_else(|| stale(not_ours))?;
    if folder.runs.live(session_id, run_epoch).is_none() {
        return Err(stale(not_ours));
    }
    match request["method"].as_str().unwrap_or_default() {
        "publish_question" => publish(&folder, session_id, run_epoch, request).await,
        "answer_question" => answer(&folder, session_id, run_epoch, request).await,
        "cancel_question" => cancel(&folder, session_id, run_epoch, request).await,
        "authorize_tool" | "authorize_subagent" | "company_tool" => {
            Err(Failure::new(PENDING_CODE, PENDING_REASON))
        }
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
