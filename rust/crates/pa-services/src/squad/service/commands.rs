//! The squad's commands (`request` … `close`), each as Node runs it: the synchronous part under
//! the state lock, then the save it waits for and the leader turn it queues.

use std::sync::Arc;

use pa_domain::company::squad::completeness::warnings_of;
use pa_domain::company::squad::leader::{SquadApproval, parse_squad_rows};
use pa_domain::company::squad::model::{
    SQUAD_EVENT_MAX_CHARS, SQUAD_EXTRA_TURNS_MAX, StoredSquadRun, append_event, request_from_item,
    squad_event,
};
use pa_domain::company::work_items::js::{js_trim, utf16_len};
use pa_domain::company::work_items::model::{TextRefusal, refuse_text};
use pa_protocol::messages::{
    SquadEventKind, SquadProposal, SquadProposalStatus, SquadRunStatus, WorkItemStatus,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::work_items::WorkItemsView;

use super::{
    Refusal, Res, SquadService, State, answered, forget, is_finished, message, refuse, remember,
};

/// The longest reply a user may give a compact run, in UTF-16 units.
const REPLY_MAX_CHARS: usize = 4000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestCommand {
    request_id: String,
    text: Option<String>,
    from_work_item_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunCommand {
    request_id: String,
    run_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProposalCommand {
    pub request_id: String,
    pub run_id: String,
    pub proposal_id: String,
    #[serde(default)]
    pub rows: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplyCommand {
    request_id: String,
    run_id: String,
    text: String,
}

fn parse<T: DeserializeOwned>(command: Value) -> Res<T> {
    serde_json::from_value(command).or_else(|error| refuse("invalid_request", error.to_string()))
}

pub(super) fn find<'a>(st: &'a mut State, run_id: &str) -> Option<&'a mut StoredSquadRun> {
    st.runs.iter_mut().find(|run| run.id == run_id)
}

fn require<'a>(st: &'a mut State, run_id: &str) -> Res<&'a mut StoredSquadRun> {
    match find(st, run_id) {
        Some(run) => Ok(run),
        None => refuse("squad_run_not_found", message::NOT_FOUND),
    }
}

fn require_proposal<'a>(run: &'a mut StoredSquadRun, id: &str) -> Res<&'a mut SquadProposal> {
    match run.proposals.iter_mut().find(|proposal| proposal.id == id) {
        Some(proposal) => Ok(proposal),
        None => refuse("squad_proposal_not_found", message::PROPOSAL_NOT_FOUND),
    }
}

/// Refuses empty or oversized typed text, and returns it trimmed.
fn typed_request(text: &str) -> Res<String> {
    match refuse_text(text) {
        Some(TextRefusal::EmptyText) => {
            refuse("empty_text", "Nội dung yêu cầu không được để trống.")
        }
        Some(TextRefusal::PromptTooLarge) => {
            refuse("prompt_too_large", "Nội dung yêu cầu vượt quá giới hạn.")
        }
        None => Ok(js_trim(text).to_owned()),
    }
}

impl SquadService {
    pub(super) async fn execute(
        self: &Arc<Self>,
        member: &str,
        command: Value,
    ) -> Result<Value, pa_rpc::RpcError> {
        let answer = match member {
            "request" => self.request(parse(command)?).await,
            "approve" => {
                let command: ProposalCommand = parse(command)?;
                self.approve_proposal(command, false)
                    .await
                    .map(|()| Value::Null)
            }
            "dismiss" => self.dismiss(parse(command)?).await,
            "retry" => self.retry(parse(command)?).await,
            "cancel" => self.cancel(parse(command)?).await,
            "remove" => self.remove(parse(command)?).await,
            "reply" => self.reply(parse(command)?).await,
            "close" => self.close(parse(command)?).await,
            other => return Err(pa_rpc::RpcError::MethodNotFound(format!("squad.{other}"))),
        };
        answer.map_err(Into::into)
    }

    /// Starts a run for typed text or a finished item; an item with an open run answers that run.
    async fn request(self: &Arc<Self>, command: RequestCommand) -> Res<Value> {
        let run_id = {
            let mut st = self.st();
            if let Some(replayed) = answered(&st, &command.request_id) {
                return Ok(json!(replayed));
            }
            let view = self.core.ports.work_items();
            if let Some(open) = open_run_for(&st, &command) {
                remember(&mut st, &command.request_id, &open);
                return Ok(json!(open));
            }
            let request = request_text(&command, &view)?;
            if self.core.ports.members(&view).is_empty() {
                return refuse("squad_no_members", message::NO_MEMBERS);
            }
            let at = self.iso();
            let run = StoredSquadRun {
                id: self.core.ports.new_id(),
                request,
                status: SquadRunStatus::Planning,
                turns: 0,
                proposals: Vec::new(),
                pending_reviews: Vec::new(),
                history: vec![squad_event(
                    &at,
                    SquadEventKind::Request,
                    None,
                    SQUAD_EVENT_MAX_CHARS,
                )],
                created_at: at.clone(),
                updated_at: at,
                from_work_item_id: command.from_work_item_id.clone(),
                compact: view.message.settings.compact_squad,
                closed: false,
                extra_turns: None,
                note: None,
                error: None,
            };
            let id = run.id.clone();
            st.runs.push(run);
            remember(&mut st, &command.request_id, &id);
            self.commit(&mut st);
            id
        };
        if let Err(error) = self.flush().await {
            {
                let mut st = self.st();
                st.runs.retain(|run| run.id != run_id);
                forget(&mut st, &command.request_id);
                self.commit(&mut st);
            }
            self.settle_rollback().await;
            return Err(error);
        }
        self.schedule_turn(&run_id);
        Ok(json!(run_id))
    }

    /// The approval the board and the automatic next-step approval share. A resent command is
    /// answered from memory; a proposal already in flight is awaited rather than approved twice.
    pub(super) async fn approve_proposal(
        self: &Arc<Self>,
        command: ProposalCommand,
        automatic: bool,
    ) -> Res<()> {
        let next = {
            let mut st = self.st();
            if answered(&st, &command.request_id).is_some() {
                return Ok(());
            }
            let view = self.core.ports.work_items();
            let run = require(&mut st, &command.run_id)?;
            let proposal = require_proposal(run, &command.proposal_id)?;
            match proposal.status {
                SquadProposalStatus::Dismissed => {
                    return refuse("squad_status", message::PROPOSAL_DISMISSED);
                }
                SquadProposalStatus::Approved => {
                    remember(&mut st, &command.request_id, &command.run_id);
                    let reviewed = super::turns::turn_if_reviewed(&st, &command.run_id);
                    drop(st);
                    if reviewed {
                        self.schedule_turn(&command.run_id);
                    }
                    Next::Done
                }
                SquadProposalStatus::Pending => Self::approval_next(&mut st, &command, &view)?,
            }
        };
        let (approval, done) = match next {
            Next::Done => return Ok(()),
            Next::Join(in_flight) => return wait_approval(in_flight).await,
            Next::Approve(approval, done) => (approval, done),
        };
        let result = self.perform_approve(&command, approval, automatic).await;
        done.send_replace(Some(result.clone()));
        let reviewed = {
            let mut st = self.st();
            st.approvals.remove(&command.proposal_id);
            result.is_ok() && super::turns::turn_if_reviewed(&st, &command.run_id)
        };
        if reviewed {
            self.schedule_turn(&command.run_id);
        }
        result
    }

    /// The rows checked, then the approval in flight to join or a new one.
    fn approval_next(st: &mut State, command: &ProposalCommand, view: &WorkItemsView) -> Res<Next> {
        let open_item = |sequence: i64| {
            view.message
                .items
                .iter()
                .find(|item| item.sequence == sequence && !is_closed_item(item.status))
                .map(|item| item.id.clone())
        };
        let checked = parse_squad_rows(&command.rows, &Self::catalog(view), &open_item)
            .or_else(|message| refuse("squad_rows_invalid", message))?;
        if let Some(in_flight) = st.approvals.get(&command.proposal_id).cloned() {
            return Ok(Next::Join(in_flight));
        }
        let (done, outcome) = watch::channel(None);
        st.approvals.insert(command.proposal_id.clone(), outcome);
        Ok(Next::Approve(checked, done))
    }

    async fn perform_approve(
        self: &Arc<Self>,
        command: &ProposalCommand,
        approval: SquadApproval,
        automatic: bool,
    ) -> Res<()> {
        // Idempotent by proposal: a retry after a failed save gets the same items back.
        let drafts = serde_json::to_value(&approval.drafts).unwrap_or(Value::Null);
        self.core
            .ports
            .create_work_items(drafts, &command.proposal_id)
            .await
            .map_err(|error| Refusal {
                code: error
                    .code
                    .unwrap_or_else(|| "company_command_failed".to_owned()),
                message: error.message,
            })?;
        {
            let mut st = self.st();
            let catalog = Self::catalog(&self.core.ports.work_items());
            let at = self.iso();
            if let Some(run) = super::commands::find(&mut st, &command.run_id) {
                let proposal = require_proposal(run, &command.proposal_id)?;
                proposal.status = SquadProposalStatus::Approved;
                proposal.warnings = warnings_of(&approval.rows, &catalog);
                proposal.rows = approval.rows;
                run.error = None;
                let count = approval.drafts.len();
                let text = if automatic {
                    format!("Tự duyệt: đã giao {count} việc.")
                } else {
                    format!("Đã giao {count} việc.")
                };
                append_event(
                    run,
                    squad_event(
                        &at,
                        SquadEventKind::Approved,
                        Some(&text),
                        SQUAD_EVENT_MAX_CHARS,
                    ),
                );
                // A compact squad plans once: each item runs to its end on its own session.
                if run.compact {
                    run.status = SquadRunStatus::Done;
                    run.pending_reviews.clear();
                    append_event(
                        run,
                        squad_event(
                            &at,
                            SquadEventKind::Done,
                            Some(message::COMPACT_PLANNED),
                            SQUAD_EVENT_MAX_CHARS,
                        ),
                    );
                } else {
                    run.status = SquadRunStatus::Working;
                }
            }
            remember(&mut st, &command.request_id, &command.run_id);
            self.commit(&mut st);
        }
        self.flush().await
    }

    /// Drops a proposal the user does not want. The run stays only if it has approved work.
    async fn dismiss(self: &Arc<Self>, command: ProposalCommand) -> Res<Value> {
        {
            let mut st = self.st();
            if answered(&st, &command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let at = self.iso();
            let run = require(&mut st, &command.run_id)?;
            let proposal = require_proposal(run, &command.proposal_id)?;
            match proposal.status {
                SquadProposalStatus::Dismissed => {
                    remember(&mut st, &command.request_id, &command.run_id);
                    return Ok(Value::Null);
                }
                SquadProposalStatus::Approved => {
                    return refuse("squad_status", message::PROPOSAL_APPROVED);
                }
                SquadProposalStatus::Pending => proposal.status = SquadProposalStatus::Dismissed,
            }
            let has_approved = run
                .proposals
                .iter()
                .any(|entry| entry.status == SquadProposalStatus::Approved);
            run.status = if has_approved {
                SquadRunStatus::Working
            } else {
                SquadRunStatus::Dismissed
            };
            run.note = None;
            append_event(
                run,
                squad_event(&at, SquadEventKind::Dismissed, None, SQUAD_EVENT_MAX_CHARS),
            );
            remember(&mut st, &command.request_id, &command.run_id);
            self.commit(&mut st);
        }
        self.flush().await?;
        self.schedule_if_reviewed(&command.run_id);
        Ok(Value::Null)
    }

    /// Asks the leader again after a failed turn. Only for runs that failed.
    async fn retry(self: &Arc<Self>, command: RunCommand) -> Res<Value> {
        let previous = {
            let mut st = self.st();
            if answered(&st, &command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let at = self.iso();
            let run = require(&mut st, &command.run_id)?;
            if run.status != SquadRunStatus::Failed {
                return refuse("squad_status", message::NOT_RETRYABLE);
            }
            let previous = run.error.take();
            run.status = SquadRunStatus::Planning;
            append_event(
                run,
                squad_event(
                    &at,
                    SquadEventKind::Request,
                    Some(message::RETRIED),
                    SQUAD_EVENT_MAX_CHARS,
                ),
            );
            remember(&mut st, &command.request_id, &command.run_id);
            self.commit(&mut st);
            previous
        };
        if let Err(error) = self.flush().await {
            {
                let mut st = self.st();
                if let Some(run) = find(&mut st, &command.run_id) {
                    run.status = SquadRunStatus::Failed;
                    run.error = previous;
                    run.history.pop();
                }
                forget(&mut st, &command.request_id);
                self.commit(&mut st);
            }
            self.settle_rollback().await;
            return Err(error);
        }
        self.schedule_turn(&command.run_id);
        Ok(Value::Null)
    }

    /// Cancels an unfinished run and its own leader turn in flight.
    async fn cancel(self: &Arc<Self>, command: RunCommand) -> Res<Value> {
        {
            let mut st = self.st();
            if answered(&st, &command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let at = self.iso();
            let abort = st.controllers.get(&command.run_id).cloned();
            let run = require(&mut st, &command.run_id)?;
            if is_finished(run.status) || run.status == SquadRunStatus::Failed {
                return refuse("squad_status", message::CANCEL_NOT_ACTIVE);
            }
            if let Some(abort) = abort {
                abort.abort();
            }
            for proposal in &mut run.proposals {
                if proposal.status == SquadProposalStatus::Pending {
                    proposal.status = SquadProposalStatus::Dismissed;
                }
            }
            run.pending_reviews.clear();
            run.status = SquadRunStatus::Stopped;
            run.error = None;
            run.note = None;
            append_event(
                run,
                squad_event(
                    &at,
                    SquadEventKind::Stopped,
                    Some(message::CANCELLED),
                    SQUAD_EVENT_MAX_CHARS,
                ),
            );
            remember(&mut st, &command.request_id, &command.run_id);
            self.commit(&mut st);
        }
        self.flush().await.map(|()| Value::Null)
    }

    /// Removes a finished run without changing any work item.
    async fn remove(self: &Arc<Self>, command: RunCommand) -> Res<Value> {
        {
            let mut st = self.st();
            if answered(&st, &command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let run = require(&mut st, &command.run_id)?;
            if !is_finished(run.status) && run.status != SquadRunStatus::Failed {
                return refuse("squad_status", message::REMOVE_NOT_FINISHED);
            }
            st.runs.retain(|run| run.id != command.run_id);
            st.turn_locks.remove(&command.run_id);
            remember(&mut st, &command.request_id, &command.run_id);
            self.commit(&mut st);
        }
        self.flush().await.map(|()| Value::Null)
    }

    /// Answers a completed compact run and grants at most five extra leader turns.
    async fn reply(self: &Arc<Self>, command: ReplyCommand) -> Res<Value> {
        {
            let mut st = self.st();
            if answered(&st, &command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let at = self.iso();
            let run = require(&mut st, &command.run_id)?;
            let text = js_trim(&command.text);
            if !run.compact
                || run.status != SquadRunStatus::Done
                || text.is_empty()
                || utf16_len(text) > REPLY_MAX_CHARS
            {
                return refuse("squad_status", message::REPLY_NOT_ALLOWED);
            }
            run.closed = false;
            run.status = SquadRunStatus::Planning;
            run.note = None;
            run.error = None;
            run.extra_turns = Some(SQUAD_EXTRA_TURNS_MAX.min(run.extra_turns.unwrap_or(0) + 1));
            let answer = format!("Trả lời của bạn: {text}");
            append_event(
                run,
                squad_event(&at, SquadEventKind::Turn, Some(&answer), REPLY_MAX_CHARS),
            );
            remember(&mut st, &command.request_id, &command.run_id);
            self.commit(&mut st);
        }
        self.flush().await?;
        self.schedule_turn(&command.run_id);
        Ok(Value::Null)
    }

    /// Closes a completed compact run after the user has read its summary.
    async fn close(self: &Arc<Self>, command: RunCommand) -> Res<Value> {
        {
            let mut st = self.st();
            if answered(&st, &command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let at = self.iso();
            let run = require(&mut st, &command.run_id)?;
            if !run.compact || run.status != SquadRunStatus::Done {
                return refuse("squad_status", message::CLOSE_NOT_ALLOWED);
            }
            run.closed = true;
            append_event(
                run,
                squad_event(
                    &at,
                    SquadEventKind::Turn,
                    Some("Người dùng đã đóng bản tổng kết."),
                    SQUAD_EVENT_MAX_CHARS,
                ),
            );
            remember(&mut st, &command.request_id, &command.run_id);
            self.commit(&mut st);
        }
        self.flush().await.map(|()| Value::Null)
    }
}

/// What the synchronous part of an approval decided.
enum Next {
    /// Answered at once.
    Done,
    /// The same proposal's approval is in flight: its outcome.
    Join(super::Approval),
    /// Approve these rows, and tell the joiners through the sender.
    Approve(SquadApproval, watch::Sender<Option<Res<()>>>),
}

/// The open run that already started from this finished item, if any (typed requests never match).
fn open_run_for(st: &State, command: &RequestCommand) -> Option<String> {
    let item = command.from_work_item_id.as_deref()?;
    if command.text.is_some() {
        return None;
    }
    st.runs
        .iter()
        .find(|run| run.from_work_item_id.as_deref() == Some(item) && !is_finished(run.status))
        .map(|run| run.id.clone())
}

/// The request's text: typed text or a finished work item, never both and never neither.
fn request_text(command: &RequestCommand, view: &crate::work_items::WorkItemsView) -> Res<String> {
    match (&command.text, &command.from_work_item_id) {
        (Some(text), None) => typed_request(text),
        (None, Some(id)) => {
            let item = view
                .message
                .items
                .iter()
                .chain(view.archived.iter())
                .find(|item| item.id == *id);
            let Some(item) = item else {
                return refuse("work_item_not_found", message::ITEM_NOT_FOUND);
            };
            if item.status != WorkItemStatus::Review || item.squad_run_id.is_some() {
                return refuse("work_item_status", message::ITEM_NOT_REVIEWABLE);
            }
            typed_request(&request_from_item(
                &item.text,
                item.acceptance.as_deref(),
                item.result.as_deref(),
            ))
        }
        _ => refuse("invalid_request", message::REQUEST_SHAPE),
    }
}

/// `isFinished` of the work items: an item that holds no more work.
fn is_closed_item(status: WorkItemStatus) -> bool {
    pa_domain::company::work_items::model::is_finished(status)
}

async fn wait_approval(mut outcome: super::Approval) -> Res<()> {
    match outcome.wait_for(Option::is_some).await {
        Ok(result) => result.clone().unwrap_or(Ok(())),
        Err(_) => Err(Refusal {
            code: "company_command_failed".to_owned(),
            message: message::UNKNOWN_ERROR.to_owned(),
        }),
    }
}
