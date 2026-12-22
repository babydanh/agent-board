//! Leader turns and what starts them: Node's `scheduleTurn`, `runTurn`, `applyReply`,
//! `onItemSettled`, the automatic approval and `onItemsChanged`.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use pa_domain::company::squad::completeness::warnings_of;
use pa_domain::company::squad::leader::{LeaderReply, parse_leader_reply, rows_of};
use pa_domain::company::squad::model::{
    SQUAD_CONTEXT_ITEMS_MAX, SQUAD_CONTEXT_RESULT_MAX_CHARS, SQUAD_CONTEXT_TEXT_MAX_CHARS,
    SQUAD_EVENT_MAX_CHARS, SquadReview, SquadReviewOutcome, StoredSquadRun, append_event,
    assignee_ref, is_open_item_status, review_key, squad_event,
};
use pa_domain::company::squad::prompt::{LeaderItemView, LeaderPromptInput, build_leader_prompt};
use pa_domain::company::work_items::conflict::{ConflictReport, describe_conflicts};
use pa_domain::company::work_items::js::clip;
use pa_domain::company::work_items::model::status_name;
use pa_protocol::messages::{
    SquadEventKind, SquadProposal, SquadProposalStatus, SquadRunStatus, WorkItem, WorkItemStatus,
};
use serde_json::{Value, json};

use super::commands::{ProposalCommand, find};
use super::{SETTLE_MEMORY_MAX, SquadService, State, is_finished, message};
use crate::squad::ports::{Abort, LeaderFailure, LeaderTurn};

/// Marks a run failed with `message`.
pub(super) fn set_failed(run: &mut StoredSquadRun, text: &str, at: &str) {
    run.status = SquadRunStatus::Failed;
    run.error = Some(text.to_owned());
    append_event(
        run,
        squad_event(
            at,
            SquadEventKind::Failed,
            Some(text),
            SQUAD_EVENT_MAX_CHARS,
        ),
    );
}

/// What a turn read when it started.
struct TurnStart {
    abort: Abort,
    started_at: String,
    reviews: Vec<SquadReview>,
    members: Vec<pa_domain::company::squad::model::SquadMember>,
    catalog: pa_domain::company::squad::model::SquadCatalog,
    open: BTreeSet<i64>,
    compact: bool,
    prompt: String,
}

impl SquadService {
    /// Queues a leader turn for a run. Turns of one run run one after another; a turn that finds
    /// nothing to do returns.
    pub(super) fn schedule_turn(self: &Arc<Self>, run_id: &str) {
        let turn_lock = {
            let mut st = self.st();
            Arc::clone(st.turn_locks.entry(run_id.to_owned()).or_default())
        };
        let (me, run_id) = (Arc::clone(self), run_id.to_owned());
        self.core.track.spawn(async move {
            let _turn = turn_lock.lock().await;
            me.run_turn(&run_id).await;
        });
    }

    pub(super) fn schedule_if_reviewed(self: &Arc<Self>, run_id: &str) {
        let reviewed = {
            let st = self.st();
            turn_if_reviewed(&st, run_id)
        };
        if reviewed {
            self.schedule_turn(run_id);
        }
    }

    /// One leader turn. Never fails: every failure is recorded on the run.
    async fn run_turn(self: &Arc<Self>, run_id: &str) {
        let Some(start) = self.begin_turn(run_id) else {
            return;
        };
        let turn = LeaderTurn {
            key: self.core.ports.new_id(),
            run_id: run_id.to_owned(),
            started_at: start.started_at.clone(),
            prompt: start.prompt.clone(),
        };
        let output = self.core.ports.leader(turn, start.abort.clone()).await;
        let mut st = self.st();
        let failure = match output {
            Ok(text) => match parse_leader_reply(
                &text,
                &start.members,
                &start.catalog,
                &start.open,
                start.compact,
            ) {
                Ok(reply) => {
                    if self.turn_counts(&st, run_id) {
                        self.apply_reply(&mut st, run_id, &reply, &start.reviews);
                    }
                    None
                }
                Err(refusal) => Some(refusal),
            },
            Err(LeaderFailure::Shown(text)) => Some(text),
            Err(LeaderFailure::Other(detail)) => Some(format!(
                "Đội trưởng gặp lỗi: {}. Thử lại.",
                clip(&detail, 200)
            )),
            Err(LeaderFailure::Unknown) => None,
        };
        if let Some(text) = failure
            && self.turn_counts(&st, run_id)
        {
            let at = self.iso();
            if let Some(run) = find(&mut st, run_id) {
                set_failed(run, &text, &at);
            }
            self.commit(&mut st);
        }
        let auto = self.take_auto_approval(&st, run_id);
        drop(st);
        // Node approves inside `applyReply`, before the turn's `finally`.
        if let Some(command) = auto {
            self.approve_automatically(command);
        }
        // The turn's progress is not stored: a final message clears it.
        if !self.is_disposed() {
            self.core.ports.publish_live(self.live(run_id, None));
        }
        let mut st = self.st();
        if st
            .controllers
            .get(run_id)
            .is_some_and(|abort| abort.same(&start.abort))
        {
            st.controllers.remove(run_id);
        }
    }

    /// The synchronous start of a turn: `None` when the run needs none now.
    fn begin_turn(self: &Arc<Self>, run_id: &str) -> Option<TurnStart> {
        let mut st = self.st();
        if self.is_disposed() {
            return None;
        }
        let run = find(&mut st, run_id)?;
        let eligible = run.status == SquadRunStatus::Planning
            || (run.status == SquadRunStatus::Working && !run.pending_reviews.is_empty());
        if !eligible {
            return None;
        }
        if run.turns >= run.max_turns() {
            let at = self.iso();
            run.status = SquadRunStatus::Stopped;
            run.note = Some(turn_cap());
            run.pending_reviews.clear();
            run.error = None;
            append_event(
                run,
                squad_event(
                    &at,
                    SquadEventKind::Stopped,
                    Some(&turn_cap()),
                    SQUAD_EVENT_MAX_CHARS,
                ),
            );
            self.commit(&mut st);
            return None;
        }
        let abort = Abort::default();
        let started_at = self.iso();
        let view = self.core.ports.work_items();
        let catalog = Self::catalog(&view);
        let members = self.core.ports.members(&view);
        let run = find(&mut st, run_id)?.clone();
        let items = item_views(&run, &view.message.items);
        let open: BTreeSet<i64> = items
            .iter()
            .filter(|item| is_open_item_status(&item.status))
            .map(|item| item.sequence)
            .collect();
        let prompt = build_leader_prompt(&LeaderPromptInput {
            folder_name: self.core.folder_name.clone(),
            request: run.request.clone(),
            repos: catalog.repos.clone(),
            agents: catalog.agents.clone(),
            auto_judge: view.message.settings.auto_judge,
            compact: run.compact,
            members: members.clone(),
            items,
            reviews: run.pending_reviews.clone(),
            history: run.history.clone(),
            turn: run.turns + 1,
            max_turns: Some(run.max_turns()),
        });
        st.controllers.insert(run_id.to_owned(), abort.clone());
        let live = json!({ "phase": "thinking", "chars": 0, "startedAt": started_at });
        self.core.ports.publish_live(self.live(run_id, Some(live)));
        Some(TurnStart {
            abort,
            started_at,
            reviews: run.pending_reviews,
            members,
            catalog,
            open,
            compact: run.compact,
            prompt,
        })
    }

    /// Whether a turn's answer still applies: not disposed, the run still there and not finished.
    fn turn_counts(&self, st: &State, run_id: &str) -> bool {
        !self.is_disposed()
            && st
                .runs
                .iter()
                .any(|run| run.id == run_id && !is_finished(run.status))
    }

    fn live(&self, run_id: &str, live: Option<Value>) -> Value {
        let mut message = json!({
            "type": "companySquadLive",
            "workspacePath": self.core.workspace_path,
            "runId": run_id,
        });
        if let Some(live) = live {
            message["live"] = live;
        }
        message
    }

    fn apply_reply(
        &self,
        st: &mut State,
        run_id: &str,
        reply: &LeaderReply,
        reviews: &[SquadReview],
    ) {
        let at = self.iso();
        let catalog = Self::catalog(&self.core.ports.work_items());
        let new_id = self.core.ports.new_id();
        let Some(run) = find(st, run_id) else { return };
        let read: Vec<String> = reviews.iter().map(stored_review_key).collect();
        run.pending_reviews
            .retain(|review| !read.contains(&stored_review_key(review)));
        run.turns += 1;
        run.note = Some(reply.note.clone());
        run.error = None;
        let said = if reply.note.is_empty() {
            "đã trả lời"
        } else {
            &reply.note
        };
        let turn = format!("Lượt {}: {said}", run.turns);
        append_event(
            run,
            squad_event(
                &at,
                SquadEventKind::Turn,
                Some(&turn),
                SQUAD_EVENT_MAX_CHARS,
            ),
        );
        if reply.done {
            run.status = SquadRunStatus::Done;
            run.pending_reviews.clear();
            let done = if reply.note.is_empty() {
                message::DONE_DEFAULT
            } else {
                &reply.note
            };
            append_event(
                run,
                squad_event(&at, SquadEventKind::Done, Some(done), SQUAD_EVENT_MAX_CHARS),
            );
        } else if reply.assignments.is_empty() {
            // A wait: the leader's items still run, and it is asked again when one settles.
            run.status = SquadRunStatus::Working;
        } else {
            let rows = rows_of(&reply.assignments);
            let warnings = warnings_of(&rows, &catalog);
            run.proposals.push(SquadProposal {
                id: new_id,
                turn: run.turns,
                note: reply.note.clone(),
                rows,
                warnings,
                status: SquadProposalStatus::Pending,
                created_at: at.clone(),
            });
            run.status = SquadRunStatus::Proposed;
            let proposed = format!("Đề xuất {} việc.", reply.assignments.len());
            append_event(
                run,
                squad_event(
                    &at,
                    SquadEventKind::Proposal,
                    Some(&proposed),
                    SQUAD_EVENT_MAX_CHARS,
                ),
            );
        }
        self.commit(st);
    }

    /// The approval of the run's newest proposal, when the turn just proposed one the board
    /// approves on its own: compact runs always, regular ones when automatic approval is on and the
    /// proposal has no warning.
    fn take_auto_approval(&self, st: &State, run_id: &str) -> Option<ProposalCommand> {
        let run = st.runs.iter().find(|run| run.id == run_id)?;
        if run.status != SquadRunStatus::Proposed || self.is_disposed() {
            return None;
        }
        let proposal = run.proposals.last()?;
        if proposal.status != SquadProposalStatus::Pending {
            return None;
        }
        let settings = self.core.ports.work_items().message.settings;
        let auto = run.compact || (settings.auto_approve_next && proposal.warnings.is_empty());
        auto.then(|| ProposalCommand {
            request_id: format!("auto:{}", proposal.id),
            run_id: run.id.clone(),
            proposal_id: proposal.id.clone(),
            rows: serde_json::to_value(&proposal.rows).unwrap_or(Value::Null),
        })
    }

    /// Approves a clean next step as the board's approval would; a failure is recorded and the
    /// proposal stays pending (a compact run gets one more turn to fix it).
    fn approve_automatically(self: &Arc<Self>, command: ProposalCommand) {
        let me = Arc::clone(self);
        self.run_now(async move {
            let run_id = command.run_id.clone();
            let Err(error) = me.approve_proposal(command, true).await else {
                return;
            };
            // The folder's work items closed first: the folder is closing, nothing to record.
            if error.code == "work_items_disposed" {
                return;
            }
            let retry = {
                let mut st = me.st();
                if me.is_disposed() {
                    return;
                }
                let at = me.iso();
                let Some(run) = find(&mut st, &run_id) else {
                    return;
                };
                let failure = format!(
                    "Không tự duyệt được đề xuất: {}.",
                    clip(&error.message, 200)
                );
                let tried = run.history.iter().any(|event| {
                    event
                        .message
                        .as_deref()
                        .is_some_and(|text| text.starts_with("Không tự duyệt được đề xuất:"))
                });
                let retry = run.compact && !tried;
                if retry {
                    run.status = SquadRunStatus::Planning;
                    let text = format!("{failure} Đội trưởng được thêm một lượt để tự sửa.");
                    append_event(
                        run,
                        squad_event(
                            &at,
                            SquadEventKind::Turn,
                            Some(&text),
                            SQUAD_EVENT_MAX_CHARS,
                        ),
                    );
                } else {
                    let text = format!("{failure} Run thất bại sau lượt sửa tự động.");
                    set_failed(run, &text, &at);
                }
                me.commit(&mut st);
                retry
            };
            if retry {
                me.schedule_turn(&run_id);
            }
        });
    }

    /// Progress lives in the work items: the squad message follows every item change of an
    /// approved run.
    pub(super) fn on_items_changed(&self) {
        if self.is_disposed() {
            return;
        }
        let mut st = self.st();
        let approved = st.runs.iter().any(|run| {
            run.proposals
                .iter()
                .any(|proposal| proposal.status == SquadProposalStatus::Approved)
        });
        if approved {
            self.commit(&mut st);
        }
    }

    /// Starts the next leader turn for a settled item of an approved run; a settle heard twice
    /// counts once.
    pub(super) fn on_item_settled(self: &Arc<Self>, item: &WorkItem) {
        let Some(proposal_id) = item.squad_run_id.as_deref() else {
            return;
        };
        if self.is_disposed() {
            return;
        }
        let mut st = self.st();
        let Some(index) = st.runs.iter().position(|run| {
            run.proposals.iter().any(|proposal| {
                proposal.id == proposal_id && proposal.status == SquadProposalStatus::Approved
            })
        }) else {
            return;
        };
        let run = &st.runs[index];
        // A compact squad planned once: its items' settles never ask the leader again.
        if is_finished(run.status) || run.compact {
            return;
        }
        let conflicts = item_conflicts(item);
        let key = format!(
            "{}|{}|{}|{}",
            item.id,
            status_name(item.status),
            item.updated_at,
            conflicts.as_deref().unwrap_or("")
        );
        if st.settles.contains(&key) {
            return;
        }
        if st.settles.len() >= SETTLE_MEMORY_MAX {
            st.settles.pop_front();
        }
        st.settles.push_back(key);
        let view = self.core.ports.work_items();
        let run = &st.runs[index];
        let finished = plan_finished(run, &view.message.items);
        let Some(outcome) = settle_outcome(
            item,
            view.message.settings.auto_judge,
            finished,
            conflicts.is_some(),
        ) else {
            return;
        };
        let result = item.result.clone().or_else(|| {
            (item.status == WorkItemStatus::Failed)
                .then(|| item.reason.clone())
                .flatten()
        });
        let review = SquadReview {
            item_id: item.id.clone(),
            at: item.updated_at.clone(),
            outcome,
            text: clip(&item.text, SQUAD_CONTEXT_TEXT_MAX_CHARS),
            result: result.map(|result| clip(&result, SQUAD_CONTEXT_RESULT_MAX_CHARS)),
            acceptance: item.acceptance.clone(),
            conflicts,
        };
        let run = &mut st.runs[index];
        let key = stored_review_key(&review);
        if run
            .pending_reviews
            .iter()
            .any(|entry| stored_review_key(entry) == key)
        {
            return;
        }
        run.pending_reviews.push(review);
        let run_id = run.id.clone();
        self.commit(&mut st);
        let reviewed = turn_if_reviewed(&st, &run_id);
        drop(st);
        if reviewed {
            self.schedule_turn(&run_id);
        }
    }
}

/// Whether the run waits for a turn on reviews it got.
pub(super) fn turn_if_reviewed(st: &State, run_id: &str) -> bool {
    st.runs.iter().any(|run| {
        run.id == run_id && run.status == SquadRunStatus::Working && !run.pending_reviews.is_empty()
    })
}

fn stored_review_key(review: &SquadReview) -> String {
    review_key(&review.item_id, &review.at, review.conflicts.as_deref())
}

fn turn_cap() -> String {
    format!(
        "Đội đã dùng hết {} lượt đề xuất. Hãy giao việc tiếp bằng tay hoặc tạo yêu cầu mới.",
        pa_domain::company::squad::model::SQUAD_MAX_TURNS
    )
}

/// The work items of a run's approved proposals, the newest kept, for the leader to read.
fn item_views(run: &StoredSquadRun, all: &[WorkItem]) -> Vec<LeaderItemView> {
    let approved = approved_ids(run);
    let sequence_by_id: HashMap<&str, i64> = all
        .iter()
        .map(|item| (item.id.as_str(), item.sequence))
        .collect();
    let ours: Vec<&WorkItem> = all
        .iter()
        .filter(|item| {
            item.squad_run_id
                .as_deref()
                .is_some_and(|id| approved.contains(&id))
        })
        .collect();
    let skip = ours.len().saturating_sub(SQUAD_CONTEXT_ITEMS_MAX);
    ours.into_iter()
        .skip(skip)
        .map(|item| LeaderItemView {
            sequence: item.sequence,
            text: item.text.clone(),
            status: status_name(item.status).to_owned(),
            assignee: assignee_ref(&item.assignee),
            priority: item.priority,
            acceptance: item.acceptance.clone(),
            depends_on: item
                .depends_on
                .iter()
                .filter_map(|id| sequence_by_id.get(id.as_str()).copied())
                .collect(),
            result: item
                .result
                .as_deref()
                .map(|result| clip(result, SQUAD_CONTEXT_RESULT_MAX_CHARS)),
        })
        .collect()
}

fn approved_ids(run: &StoredSquadRun) -> Vec<&str> {
    run.proposals
        .iter()
        .filter(|proposal| proposal.status == SquadProposalStatus::Approved)
        .map(|proposal| proposal.id.as_str())
        .collect()
}

/// What a settled item tells the leader, or `None` when the leader need not read it now.
fn settle_outcome(
    item: &WorkItem,
    auto_judge: bool,
    finished: bool,
    conflicted: bool,
) -> Option<SquadReviewOutcome> {
    match item.status {
        WorkItemStatus::Review => (!auto_judge || conflicted).then_some(SquadReviewOutcome::Review),
        WorkItemStatus::Failed => Some(SquadReviewOutcome::Failed),
        WorkItemStatus::Done => (auto_judge || finished).then_some(SquadReviewOutcome::Done),
        _ => None,
    }
}

/// The overlaps the board names for an item, such as "#3, checkout chính"; `None` when none.
fn item_conflicts(item: &WorkItem) -> Option<String> {
    let conflicts = item.conflicts.as_ref()?;
    let names = describe_conflicts(&ConflictReport {
        sequences: conflicts.sequences.clone(),
        main: conflicts.main,
    });
    (!names.is_empty()).then(|| names.join(", "))
}

/// Whether every item of the run's approved proposals has finished.
fn plan_finished(run: &StoredSquadRun, items: &[WorkItem]) -> bool {
    let approved = approved_ids(run);
    let mut plan = items
        .iter()
        .filter(|item| {
            item.squad_run_id
                .as_deref()
                .is_some_and(|id| approved.contains(&id))
        })
        .peekable();
    plan.peek().is_some() && plan.all(|item| !is_open_item_status(status_name(item.status)))
}
