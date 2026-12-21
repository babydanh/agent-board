//! What a coordinator command asks of a live run (`companyRuntime.ts`): the answer to a question
//! the run asked (`onQuestionAnswered`) and the cooperative pause and resume of its process.
//!
//! Scope: per call; the run belongs to the folder's [`crate::company::runs::Runs`].

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use pa_os::supervisor::{POLL_INTERVAL, QUIESCE_TIMEOUT};
use pa_protocol::messages::{CompanySessionLogEntryKind, Question, QuestionKind};
use serde_json::{Map, Value, json};

use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::runs::{Run, bridge_failure};

/// `nativeAnswers`: the board's answers as the native dialog takes them; a prompt with nothing
/// chosen and no text is left out.
pub(crate) fn native_answers(question: &Question, answers: &Map<String, Value>) -> Vec<Value> {
    question
        .questions
        .iter()
        .filter_map(|prompt| {
            let given = answers.get(&prompt.id)?;
            let selected: Vec<&str> = labels(prompt, given);
            let custom = given["text"].as_str().filter(|t| !t.trim().is_empty());
            if selected.is_empty() && custom.is_none() {
                return None;
            }
            let mut answer = json!({ "id": prompt.id, "selectedOptions": selected });
            if let Some(custom) = custom {
                answer["customInput"] = json!(custom);
            }
            answer["multi"] = json!(prompt.multi == Some(true));
            Some(answer)
        })
        .collect()
}

fn labels<'a>(prompt: &'a pa_protocol::messages::QuestionPrompt, given: &Value) -> Vec<&'a str> {
    given["selectedIndices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .filter_map(|i| usize::try_from(i).ok())
        .filter_map(|i| prompt.options.get(i).map(|o| o.label.as_str()))
        .collect()
}

/// The follow-up turn's lines, one per answered prompt (in key order: Node keeps the browser's
/// order, which is the prompts' order for ids the board mints).
fn answer_text(question: &Question, answers: &Map<String, Value>) -> String {
    answers
        .iter()
        .map(|(id, given)| {
            let chosen = question
                .questions
                .iter()
                .find(|p| &p.id == id)
                .map_or_else(Vec::new, |p| labels(p, given));
            let chosen = if chosen.is_empty() {
                "no option selected".to_owned()
            } else {
                chosen.join(", ")
            };
            match given["text"].as_str() {
                Some(text) => format!("{id}: {chosen} — {text}"),
                None => format!("{id}: {chosen}"),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `onQuestionAnswered` (callers do not hold the queue): the live run that asked hears the
/// answer, as the closing of its own native dialog or as a follow-up turn.
///
/// # Errors
/// The follow-up turn's dispatch failure; a dialog that cannot be closed is only logged.
pub async fn on_question_answered(
    folder: &Folder,
    dist_dir: &Path,
    question: &Question,
    answers: &Map<String, Value>,
) -> Result<(), Failure> {
    let runs = &folder.runs;
    let Some(run) = runs.live(&question.session_id, question.run_epoch) else {
        return Ok(());
    };
    let log = |text: &str| {
        runs.log_entry(
            folder,
            &question.session_id,
            run.run_epoch,
            CompanySessionLogEntryKind::Question,
            text,
        );
    };
    log("Người dùng đã trả lời câu hỏi.");
    // An answered approval releases exactly the call it was bound to; nothing else the session
    // asked for becomes permitted, and the run hears no turn about it.
    if question
        .action_digest
        .as_deref()
        .is_some_and(|digest| run.release_approval(digest))
    {
        return Ok(());
    }
    if question.kind == QuestionKind::Clarification && question.native_tool_call_id.is_some() {
        let input = json!({
            "questionId": question.id, "runEpoch": run.run_epoch,
            "answers": native_answers(question, answers),
        });
        let delivered = match run.bridge() {
            Ok(bridge) => bridge
                .answer_question(&input.to_string())
                .await
                .map_err(bridge_failure),
            Err(error) => Err(error),
        };
        if let Err(error) = delivered {
            let reason = error.message.unwrap_or(error.code);
            log(&format!(
                "Không chuyển được câu trả lời vào phiên: {reason}"
            ));
        }
        return Ok(());
    }
    let text = format!(
        "The user answered {}:\n{}",
        question.title,
        answer_text(question, answers)
    );
    runs.dispatch(
        folder,
        &question.session_id,
        &text,
        "follow_up",
        &[],
        dist_dir,
    )
    .await
}

/// The supervisor's cooperative `pause` for a live run (callers hold the queue; nothing here
/// commits): the turn is aborted, then the run gets `QUIESCE_TIMEOUT` to go quiet. Nothing is
/// killed either way.
///
/// # Errors
/// `company_pause_failed` when the abort is refused or never acknowledged.
pub async fn pause(run: &Arc<Run>) -> Result<Value, Failure> {
    let aborted = match run.bridge() {
        Ok(bridge) => bridge.abort().await.map_err(bridge_failure),
        Err(error) => Err(error),
    };
    if let Err(error) = aborted {
        let reason = error.message.unwrap_or(error.code);
        return Err(Failure::new(
            "company_pause_failed",
            format!("Pause could not abort run {}: {reason}", run.key()),
        ));
    }
    let deadline = Instant::now() + QUIESCE_TIMEOUT;
    while run.busy() && Instant::now() < deadline {
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    let status = if run.busy() { "pausing" } else { "paused" };
    Ok(json!({ "status": status }))
}

/// Resume of a paused live run: its process takes the next turn (Node starts a second run
/// under the same PTY key, which the PTY host refuses, so its resume ends crashed).
///
/// # Errors
/// The delivery's failure.
pub async fn resume(run: &Arc<Run>) -> Result<Value, Failure> {
    let request_id = crate::discovery::random_uuid()
        .map_err(|e| Failure::new("company_command_failed", e.to_string()))?;
    let turn = json!({ "requestId": request_id, "text": "You were paused. Wait for the next instruction.", "runEpoch": run.run_epoch });
    run.set_busy(true);
    let sent = match run.bridge() {
        Ok(bridge) => bridge
            .send_prompt(&turn.to_string())
            .await
            .map_err(bridge_failure),
        Err(error) => Err(error),
    };
    if let Err(error) = sent {
        run.set_busy(false);
        return Err(error);
    }
    let mut answer = json!({ "status": "busy" });
    answer["effectiveModel"] = json!(run.effective_model());
    Ok(answer)
}
