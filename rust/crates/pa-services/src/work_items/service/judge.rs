//! The judge flow (a review item is judged once its conflicts clear) and the conflict check.

use std::sync::Arc;

use pa_domain::company::work_items::conflict::{
    ConflictCheckout, conflicts_for, describe_conflicts,
};
use pa_domain::company::work_items::js::clip;
use pa_domain::company::work_items::judge::{
    JUDGE_RESULT_MAX_CHARS, JudgeAction, JudgeInput, JudgeProgress, JudgeReply, build_judge_prompt,
    decide_judge_action, parse_judge_reply, passed_message,
};
use pa_domain::company::work_items::model::{
    JUDGE_ERROR_MAX_CHARS, WORK_ITEM_REASON_MAX_CHARS, is_finished, make_event,
};
use pa_domain::company::work_items::scheduler::role_name;
use pa_domain::company::work_items::text::without_terminal_escapes;
use pa_protocol::messages::{
    LedgerOverlapScan, WorkItemEventKind, WorkItemJudge, WorkItemJudgeStatus, WorkItemJudgeVerdict,
    WorkItemStatus,
};

use super::errors::describe;
use super::items::ItemRef;
use super::rules::push_event;
use super::state::State;
use super::{Abort, WorkItemService};

fn judge_record(
    status: WorkItemJudgeStatus,
    verdict: Option<WorkItemJudgeVerdict>,
    reason: Option<String>,
    error: Option<String>,
    follow_ups: i64,
) -> WorkItemJudge {
    WorkItemJudge {
        status,
        verdict,
        reason,
        error,
        follow_ups,
    }
}

impl State {
    /// Checks conflicts, then judges a review item when autoJudge is on. The check comes first so
    /// the judge reads current overlaps, and a conflicting item is never passed.
    pub(super) fn judge_after_review(&self, id: &str) {
        if self.core.is_disposed() {
            return;
        }
        let id = id.to_owned();
        self.core.spawn(|service| async move {
            service.refresh_conflicts().await;
            let mut st = service.st();
            let reviewing = st
                .items
                .get(&id)
                .is_some_and(|item| item.status == WorkItemStatus::Review);
            if st.settings.auto_judge && reviewing {
                st.start_judge(&id);
            }
        });
    }

    /// Starts one judge turn for a review item, or holds it while a conflict stands. A turn already
    /// in flight is never doubled. The caller decides whether automatic judging applies.
    pub(super) fn start_judge(&mut self, id: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        if self.core.is_disposed()
            || item.status != WorkItemStatus::Review
            || self.judge_runs.contains_key(id)
        {
            return;
        }
        let follow_ups = item.judge.as_ref().map_or(0, |judge| judge.follow_ups);
        if self.conflict_reports.contains_key(id) {
            self.set_judge(
                id,
                judge_record(WorkItemJudgeStatus::Waiting, None, None, None, follow_ups),
            );
            self.commit();
            return;
        }
        self.judge_seq += 1;
        let run_id = self.judge_seq;
        let abort = Abort::default();
        self.judge_runs
            .insert(id.to_owned(), (run_id, abort.clone()));
        self.set_judge(
            id,
            judge_record(WorkItemJudgeStatus::Running, None, None, None, follow_ups),
        );
        self.commit();
        let prompt = self.judge_prompt(id);
        let Some(item_ref) = self.items.item_ref(id) else {
            return;
        };
        self.core.spawn(move |service| async move {
            service.run_judge(item_ref, run_id, prompt, abort).await;
        });
    }

    fn set_judge(&mut self, id: &str, judge: WorkItemJudge) {
        if let Some(item) = self.items.get_mut(id) {
            item.judge = Some(judge);
        }
    }

    /// What the judge reads about one review item: its text, its result, and the overlaps it has now.
    fn judge_prompt(&self, id: &str) -> String {
        let Some(item) = self.items.get(id) else {
            return String::new();
        };
        let conflicts = self
            .conflict_reports
            .get(id)
            .map_or_default(describe_conflicts);
        // A result saved before colour codes were dropped still carries them; the judge reads plain text.
        let result = item
            .result
            .as_deref()
            .map(|result| clip(&without_terminal_escapes(result), JUDGE_RESULT_MAX_CHARS));
        build_judge_prompt(&JudgeInput {
            text: &item.text,
            acceptance: item.acceptance.as_deref(),
            agent: item.agent.as_deref(),
            role: item.role.map(role_name),
            read_only: self.is_read_only(item.agent.as_deref()),
            result: result.as_deref(),
            conflicts: &conflicts,
            evidence_asked: item.judge_evidence_asked,
        })
    }

    /// Applies a valid judge reply: pass finishes the item, a follow-up sends the agent back, else the user decides.
    pub(super) fn apply_judge_reply(&mut self, id: &str, reply: &JudgeReply) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        let follow_ups = item.judge.as_ref().map_or(0, |judge| judge.follow_ups);
        let action = decide_judge_action(
            reply,
            JudgeProgress {
                follow_ups,
                evidence_asked: item.judge_evidence_asked,
            },
        );
        let verdict = |follow_ups| {
            judge_record(
                WorkItemJudgeStatus::Verdict,
                Some(reply.verdict),
                Some(reply.reason.clone()),
                None,
                follow_ups,
            )
        };
        match action {
            JudgeAction::Pass => {
                if self.conflict_reports.contains_key(id) {
                    self.set_judge(
                        id,
                        judge_record(WorkItemJudgeStatus::Waiting, None, None, None, follow_ups),
                    );
                    self.commit();
                } else {
                    self.finish_by_judge(id, &reply.reason);
                }
            }
            JudgeAction::FollowUp {
                text,
                evidence_asked,
            } => {
                self.set_judge(id, verdict(follow_ups + 1));
                let Some(item) = self.items.get(id) else {
                    return;
                };
                let prompt = self.prompt_for(
                    &text,
                    item.acceptance.as_deref(),
                    item.agent.as_deref(),
                    &item.assignee,
                );
                if let Some(item) = self.items.get_mut(id) {
                    item.judge_evidence_asked = evidence_asked;
                }
                let note = clip(
                    &format!("Giám khảo: {}", reply.reason),
                    WORK_ITEM_REASON_MAX_CHARS,
                );
                self.requeue(id, prompt, WorkItemEventKind::FollowedUp, &note);
                self.commit();
                self.core.schedule_reconcile();
            }
            JudgeAction::NeedsInput { reason } => {
                self.set_judge(id, verdict(follow_ups));
                let shown = clip(&reason, WORK_ITEM_REASON_MAX_CHARS);
                self.set_status(id, WorkItemStatus::NeedsInput, Some(&shown), &reason);
                self.notify_settled(id);
            }
        }
    }

    /// The judge passed the item: it is done, as if the user had said so, and its dependents may start.
    fn finish_by_judge(&mut self, id: &str, reason: &str) {
        let at = self.iso();
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let follow_ups = item.judge.as_ref().map_or(0, |judge| judge.follow_ups);
        item.judge = Some(judge_record(
            WorkItemJudgeStatus::Verdict,
            Some(WorkItemJudgeVerdict::Pass),
            Some(reason.to_owned()),
            None,
            follow_ups,
        ));
        item.status = WorkItemStatus::Done;
        item.updated_at.clone_from(&at);
        item.reason = None;
        push_event(
            item,
            make_event(
                &at,
                WorkItemEventKind::Status,
                Some(&passed_message(reason)),
            ),
        );
        self.commit();
        self.notify_settled(id);
        self.core.schedule_reconcile();
    }

    /// The judge failed or sent an unusable reply. The item stays in review and nothing is sent.
    pub(super) fn judge_error(&mut self, id: &str, message: &str) {
        let error = clip(message, JUDGE_ERROR_MAX_CHARS);
        let at = self.iso();
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let follow_ups = item.judge.as_ref().map_or(0, |judge| judge.follow_ups);
        item.judge = Some(judge_record(
            WorkItemJudgeStatus::Error,
            None,
            None,
            Some(error.clone()),
            follow_ups,
        ));
        push_event(
            item,
            make_event(
                &at,
                WorkItemEventKind::Note,
                Some(&format!("Giám khảo lỗi: {error}")),
            ),
        );
        self.commit();
    }

    /// Stops a judge turn in flight. A settled item drops its judge state; an open one is marked interrupted.
    pub(super) fn abort_judge(&mut self, id: &str) {
        if let Some((_, abort)) = self.judge_runs.remove(id) {
            abort.abort();
        }
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let finished = is_finished(item.status);
        let Some(judge) = item.judge.as_mut() else {
            return;
        };
        if !matches!(
            judge.status,
            WorkItemJudgeStatus::Running | WorkItemJudgeStatus::Waiting
        ) {
            return;
        }
        if finished {
            item.judge = None;
        } else {
            judge.status = WorkItemJudgeStatus::Interrupted;
        }
    }

    /// Whether the judge turn `run_id` of `id` is still the one that may apply.
    fn judge_is_current(&self, id: &str, run_id: u64) -> bool {
        self.judge_runs
            .get(id)
            .is_some_and(|(current, _)| *current == run_id)
    }
}

impl WorkItemService {
    /// One judge turn. A reply that no longer applies, because the item moved on, is discarded unread.
    pub(super) async fn run_judge(
        self: Arc<Self>,
        item: ItemRef,
        run_id: u64,
        prompt: String,
        abort: Abort,
    ) {
        let answer = self.core.ports.judge(prompt, abort).await;
        let mut st = self.st();
        if !st.judge_is_current(&item.id, run_id) {
            return;
        }
        st.judge_runs.remove(&item.id);
        let raw = match answer {
            Ok(raw) => raw,
            // Node may still run the turn: no error is recorded for an answer the dispose cut off.
            Err(error) if error.is_outcome_unknown() => return,
            Err(error) => {
                st.judge_error(&item.id, &describe(&error));
                return;
            }
        };
        let reviewing = st.items.get(&item.id).is_some_and(|current| {
            st.items.is_current(&item) && current.status == WorkItemStatus::Review
        });
        if !reviewing {
            return;
        }
        match parse_judge_reply(&raw) {
            Ok(reply) => st.apply_judge_reply(&item.id, &reply),
            Err(error) => st.judge_error(&item.id, &error),
        }
    }

    /// Reads the ledger's overlaps for the open editing items and records each item's conflicts. A
    /// new or cleared conflict is noted on the item; a review item that gained one is reported to
    /// the squad. A review item whose judge waited on a conflict is judged once that conflict
    /// clears. An unreadable ledger keeps the last answer.
    pub(super) async fn refresh_conflicts(self: &Arc<Self>) {
        let open: Vec<String> = {
            let mut st = self.st();
            if st.conflict_refreshing || self.core.is_disposed() {
                return;
            }
            let open = st.open_editing_ids();
            st.conflict_refreshing = true;
            if !open.is_empty() {
                st.last_conflict_at = Some(st.now());
            }
            open
        };
        let scans: Vec<LedgerOverlapScan> = if open.is_empty() {
            Vec::new()
        } else if let Ok(scans) = self.core.ports.overlaps().await {
            scans
        } else {
            self.st().conflict_refreshing = false;
            return;
        };
        let mut st = self.st();
        st.conflict_refreshing = false;
        st.record_conflicts(&open, &scans);
    }
}

impl State {
    /// Ids of the open items an editing agent works on: running, waiting on input, or in review.
    fn open_editing_ids(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|item| {
                matches!(
                    item.status,
                    WorkItemStatus::Running | WorkItemStatus::NeedsInput | WorkItemStatus::Review
                ) && !self.is_read_only(item.agent.as_deref())
            })
            .map(|item| item.id.clone())
            .collect()
    }

    fn record_conflicts(&mut self, open: &[String], scans: &[LedgerOverlapScan]) {
        let checkouts: Vec<ConflictCheckout> = open
            .iter()
            .filter_map(|id| self.items.get(id))
            .map(|item| ConflictCheckout {
                sequence: item.sequence,
                checkout: item
                    .worktree
                    .as_ref()
                    .map(|worktree| worktree.path.clone())
                    .or_else(|| item.repo.clone())
                    .unwrap_or_else(|| self.workspace().to_owned()),
            })
            .collect();
        let found = conflicts_for(scans, &checkouts);
        let at = self.iso();
        let mut changed: Vec<String> = Vec::new();
        for id in open {
            let Some(sequence) = self.items.get(id).map(|item| item.sequence) else {
                continue;
            };
            let report = found.get(&sequence);
            let was = self
                .conflict_reports
                .get(id)
                .map_or_default(describe_conflicts);
            let now = report.map_or_default(describe_conflicts);
            if was.join(", ") == now.join(", ") {
                continue;
            }
            match report {
                Some(report) => {
                    self.conflict_reports.insert(id.clone(), report.clone());
                }
                None => {
                    self.conflict_reports.remove(id);
                }
            }
            let note = if now.is_empty() {
                "Hết xung đột.".to_owned()
            } else {
                format!("Xung đột với {}.", now.join(", "))
            };
            let auto_judge = self.settings.auto_judge;
            let Some(item) = self.items.get_mut(id) else {
                continue;
            };
            push_event(item, make_event(&at, WorkItemEventKind::Note, Some(&note)));
            if item.status == WorkItemStatus::Review {
                item.updated_at.clone_from(&at);
                // A conflict holds the judge. A judge already running checks the conflict when it replies.
                let running = item
                    .judge
                    .as_ref()
                    .is_some_and(|j| j.status == WorkItemJudgeStatus::Running);
                if report.is_some() && auto_judge && !running {
                    let follow_ups = item.judge.as_ref().map_or(0, |judge| judge.follow_ups);
                    item.judge = Some(judge_record(
                        WorkItemJudgeStatus::Waiting,
                        None,
                        None,
                        None,
                        follow_ups,
                    ));
                }
            }
            changed.push(id.clone());
        }
        let keep: std::collections::HashSet<&String> = open.iter().collect();
        self.conflict_reports.retain(|id, _| keep.contains(id));
        if !changed.is_empty() {
            self.commit();
        }
        for id in &changed {
            if self
                .items
                .get(id)
                .is_some_and(|item| item.status == WorkItemStatus::Review)
            {
                self.notify_settled(id);
            }
        }
        for id in open {
            let waiting = self.items.get(id).is_some_and(|item| {
                item.status == WorkItemStatus::Review
                    && item
                        .judge
                        .as_ref()
                        .is_some_and(|j| j.status == WorkItemJudgeStatus::Waiting)
            });
            if waiting && !self.conflict_reports.contains_key(id) {
                self.start_judge(id);
            }
        }
    }
}
