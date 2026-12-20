//! The commands the board sends (Node's public `WorkItemService` methods).

use std::collections::HashMap;
use std::sync::Arc;

use pa_domain::company::work_items::js::clip;
use pa_domain::company::work_items::model::{
    AgentObservation, ROLE_DESCRIPTION_MAX_CHARS, StoredWorkItem, WORK_ITEM_REASON_MAX_CHARS,
    assignee_key, can_cancel, can_follow_up, can_mark, can_reassign, is_finished, is_uuid,
    make_event, observe_session_status, reason, refuse_text,
};
use pa_domain::company::work_items::scheduler::{checkout_key, is_inside_repo};
use pa_domain::company::work_items::settings::{is_squad_settings, parse_squad_settings};
use pa_domain::company::work_items::worktree::WorktreeRemoval;
use pa_protocol::messages::{
    AgentRole, WorkItemAssigneeKind, WorkItemEventKind, WorkItemJudgeStatus, WorkItemJudgeVerdict,
    WorkItemStatus, WorkItemVerdict, WorkItemWorktree,
};
use serde_json::{Value, json};

use super::WorkItemService;
use super::args::{
    Assign, ById, Cancel, Create, Draft, Mark, SetDependencies, SetRole, SetSettings, WithText,
    parse_assignee,
};
use super::errors::{Refusal, Res, awaited_message, msg, plain, refuse, save_failed, text_refusal};
use super::items::ItemRef;
use super::rules::{apply_fields, push_event};
use super::state::State;

impl State {
    /// Ids of the items one squad run already created, oldest first.
    fn ids_of_run(&self, run: &str) -> Vec<String> {
        let mut items: Vec<&StoredWorkItem> = self
            .items
            .iter()
            .filter(|item| item.squad_run_id.as_deref() == Some(run))
            .collect();
        items.sort_by_key(|item| item.sequence);
        items.into_iter().map(|item| item.id.clone()).collect()
    }

    /// The history line for a changed wait list, naming the waited-for items by #n.
    fn wait_note(&self, depends_on: &[String]) -> String {
        if depends_on.is_empty() {
            return "Bỏ hết việc chờ.".to_owned();
        }
        let names: Vec<String> = depends_on
            .iter()
            .map(|id| format!("#{}", self.items.get(id).map_or(0, |item| item.sequence)))
            .collect();
        format!("Chờ việc {}.", names.join(", "))
    }

    /// The open items (not done or failed) whose wait list names this item, oldest first.
    fn open_waiters_of(&self, id: &str) -> Vec<i64> {
        let mut waiters: Vec<i64> = self
            .items
            .iter()
            .filter(|item| !is_finished(item.status) && item.depends_on.iter().any(|dep| dep == id))
            .map(|item| item.sequence)
            .collect();
        waiters.sort_unstable();
        waiters
    }

    /// Maps each draft's wait list to real ids: ids named outright, and batch positions to the ids
    /// minted for them. Refuses a position outside the batch or on the draft itself, and any loop.
    fn resolve_batch_dependencies(&self, plans: &[(Draft, String)]) -> Res<Vec<Vec<String>>> {
        let mut waits: Vec<Vec<String>> = Vec::new();
        for (index, (draft, _)) in plans.iter().enumerate() {
            let mut wait = draft.depends_on.clone();
            for position in &draft.depends_on_drafts {
                let target = position
                    .filter(|position| *position != index)
                    .and_then(|position| plans.get(position));
                wait.push(
                    target
                        .ok_or_else(|| refuse("dependency_invalid", msg::BAD_ROW))?
                        .1
                        .clone(),
                );
            }
            waits.push(wait);
        }
        let batch: HashMap<String, Vec<String>> = plans
            .iter()
            .zip(&waits)
            .map(|((_, id), wait)| (id.clone(), wait.clone()))
            .collect();
        for ((_, id), wait) in plans.iter().zip(&waits) {
            self.refuse_batch_depends_on(id, wait, &batch)?;
        }
        Ok(waits)
    }
}

impl WorkItemService {
    // --- plumbing every command shares ---------------------------------------------------------

    /// Waits for pending writes and reports the last failed one, so a command can say so.
    pub(super) async fn flush(&self) -> Res<()> {
        self.core.writer.settle().await;
        match self.core.writer.take_error() {
            Some(_) => Err(save_failed()),
            None => Ok(()),
        }
    }

    /// Runs a pass once a command's change is on disk. The command already succeeded: a save that
    /// fails during this pass leaves the item queued with the save-failed reason (nothing is sent),
    /// so the failure is not reported as the command's.
    async fn reconcile_after_save(self: &Arc<Self>) {
        self.reconcile_now().await;
        self.core.writer.settle().await;
        let _ = self.core.writer.take_error();
    }

    /// Saves a rollback, then drops its error: the command that asked for the change already
    /// reports its own failure, and a later command must not inherit this one.
    async fn settle_rollback(&self) {
        self.st().commit();
        self.core.writer.settle().await;
        let _ = self.core.writer.take_error();
    }

    /// Saves newly created items before anything is sent. When the save fails they are dropped
    /// again (and the request forgotten), so a refused command never reaches an agent later.
    async fn commit_or_discard(&self, ids: &[String], request_id: Option<&str>) -> Res<()> {
        self.st().commit();
        let Err(error) = self.flush().await else {
            return Ok(());
        };
        {
            let mut st = self.st();
            for id in ids {
                st.items.remove(id);
            }
            if let Some(request_id) = request_id {
                st.forget(request_id);
            }
        }
        self.settle_rollback().await;
        Err(error)
    }

    /// Saves a requeued item before anything is sent. When the save fails the item goes back to
    /// how it was (and the request is forgotten), so a refused command never reaches an agent later.
    async fn commit_or_restore(&self, before: StoredWorkItem, request_id: &str) -> Res<()> {
        self.st().commit();
        let Err(error) = self.flush().await else {
            return Ok(());
        };
        {
            let mut st = self.st();
            st.items.insert(before);
            st.forget(request_id);
        }
        self.settle_rollback().await;
        Err(error)
    }

    /// Reads the folder's repos and omp agents. A failed read keeps the lists it had. Returns
    /// whether the lists changed.
    pub(super) async fn refresh_catalog(&self) -> bool {
        let Ok(next) = self.core.ports.catalog().await else {
            return false;
        };
        let mut st = self.st();
        let changed = next != st.catalog;
        st.catalog = next;
        changed
    }

    async fn read_catalog(&self) {
        if self.refresh_catalog().await {
            self.st().publish_state();
        }
    }

    /// The answer already given to this request, or `None`. A new request reads the catalog first.
    async fn catalog_for(&self, request_id: &str) -> Option<String> {
        if let Some(answer) = self.st().replay(request_id) {
            return Some(answer.to_owned());
        }
        self.read_catalog().await;
        self.st().replay(request_id).map(str::to_owned)
    }

    // --- create ----------------------------------------------------------------------------------

    /// Creates one item for an assignee. It is sent when the scheduler lets it start, and queued
    /// until then. The same request id twice creates nothing new and answers with the first item's id.
    pub(super) async fn create(self: &Arc<Self>, command: Create) -> Res<Value> {
        if let Some(answer) = self.catalog_for(&command.request_id).await {
            return Ok(json!(answer));
        }
        let id = {
            let mut st = self.st();
            let (assignee, fields) = st.validate_draft(&command.draft)?;
            let id = st.ports().new_id();
            st.add_item(
                &command.draft,
                &assignee,
                &id,
                &command.draft.depends_on,
                &fields,
                None,
            );
            st.remember(&command.request_id, &id);
            id
        };
        self.commit_or_discard(std::slice::from_ref(&id), Some(&command.request_id))
            .await?;
        self.reconcile_after_save().await;
        Ok(json!(id))
    }

    /// Phase 2 entry point: creates several items for one squad run. Idempotent by `squadRunId`: a
    /// run that already has items answers with those ids and creates nothing more.
    pub(super) async fn create_work_items(
        self: &Arc<Self>,
        drafts: Vec<Draft>,
        run: String,
    ) -> Res<Value> {
        if !is_uuid(&run) {
            return Err(refuse("invalid_request", "Mã lượt squad phải là UUID."));
        }
        let answered = self.st().ids_of_run(&run);
        if !answered.is_empty() {
            return Ok(json!(answered));
        }
        self.read_catalog().await;
        let ids = {
            let mut st = self.st();
            let again = st.ids_of_run(&run);
            if !again.is_empty() {
                return Ok(json!(again));
            }
            let mut plans = Vec::new();
            let mut checked = Vec::new();
            for draft in drafts {
                let id = st.ports().new_id();
                checked.push(st.validate_draft(&draft)?);
                plans.push((draft, id));
            }
            let waits = st.resolve_batch_dependencies(&plans)?;
            for (index, (draft, id)) in plans.iter().enumerate() {
                let (assignee, fields) = &checked[index];
                st.add_item(draft, assignee, id, &waits[index], fields, Some(&run));
            }
            // Waits on items of this batch can only be named once all of them exist.
            for (_, id) in &plans {
                let waits = st
                    .items
                    .get(id)
                    .map_or_default(|item| item.depends_on.clone());
                let sequences = st.sequences_of(&waits);
                if let Some(item) = st.items.get_mut(id) {
                    item.wait_sequences = sequences;
                }
            }
            plans.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
        };
        self.commit_or_discard(&ids, None).await?;
        self.reconcile_after_save().await;
        Ok(json!(ids))
    }

    // --- changing an item ------------------------------------------------------------------------

    /// Gives an item to another assignee, and sets its repo, role, areas and agent to the fields
    /// sent (an absent field is cleared). The item is then queued again; the scheduler decides when.
    pub(super) async fn assign(self: &Arc<Self>, command: Assign) -> Res<Value> {
        if self.catalog_for(&command.request_id).await.is_some() {
            return Ok(Value::Null);
        }
        let before = {
            let mut st = self.st();
            let item = st.require_item(&command.id)?;
            if !can_reassign(item.status) {
                return Err(State::refuse_status(item.status));
            }
            let assignee = parse_assignee(&command.assignee)
                .ok_or_else(|| refuse("assignee_invalid", msg::ASSIGNEE_INVALID))?;
            st.assert_reachable(&assignee)?;
            let fields = st.prepare_fields(&command.fields)?;
            let before = st.require_item(&command.id)?.clone();
            if assignee.kind != WorkItemAssigneeKind::Agy {
                st.stop_agy_run(&command.id);
            }
            let prompt = st.prompt_for(
                &before.text,
                before.acceptance.as_deref(),
                fields.agent.as_deref(),
                &assignee,
            );
            if let Some(item) = st.items.get_mut(&command.id) {
                item.assignee = assignee;
                if item.assignee.kind != WorkItemAssigneeKind::Claude {
                    item.claude_run = None;
                }
                if item.assignee.kind != WorkItemAssigneeKind::Agy {
                    item.agy_run = None;
                }
                apply_fields(item, &fields);
            }
            st.requeue(
                &command.id,
                prompt,
                WorkItemEventKind::Assigned,
                "Giao lại cho agent khác.",
            );
            st.remember(&command.request_id, "");
            before
        };
        self.commit_or_restore(before, &command.request_id).await?;
        self.reconcile_after_save().await;
        Ok(Value::Null)
    }

    /// Sends one more prompt to an item's assignee. Only for items in review or failed.
    pub(super) async fn follow_up(self: &Arc<Self>, command: WithText) -> Res<Value> {
        if self.catalog_for(&command.request_id).await.is_some() {
            return Ok(Value::Null);
        }
        let before = {
            let mut st = self.st();
            let item = st.require_item(&command.id)?;
            if !can_follow_up(item.status) {
                return Err(State::refuse_status(item.status));
            }
            if let Some(refusal) = refuse_text(&command.text) {
                return Err(text_refusal(refusal));
            }
            let text = command.text.trim().to_owned();
            st.assert_reachable(&item.assignee)?;
            let before = item.clone();
            let prompt = st.prompt_for(
                &text,
                before.acceptance.as_deref(),
                before.agent.as_deref(),
                &before.assignee,
            );
            let note = clip(&text, WORK_ITEM_REASON_MAX_CHARS);
            st.requeue(&command.id, prompt, WorkItemEventKind::FollowedUp, &note);
            st.remember(&command.request_id, "");
            before
        };
        self.commit_or_restore(before, &command.request_id).await?;
        self.st().abort_judge(&command.id);
        self.reconcile_after_save().await;
        Ok(Value::Null)
    }

    /// The user's verdict: done or failed. Sends nothing to any agent.
    pub(super) async fn mark(self: &Arc<Self>, command: Mark) -> Res<Value> {
        let done = command.verdict == WorkItemVerdict::Done;
        {
            let mut st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let status = st.require_item(&command.id)?.status;
            if !can_mark(status, command.verdict) {
                let text = if status == WorkItemStatus::Done {
                    msg::DONE
                } else {
                    msg::STATUS
                };
                return Err(refuse("work_item_status", text));
            }
            let at = st.iso();
            st.observed_busy.remove(&command.id);
            st.stop_claude_run(&command.id);
            st.stop_agy_run(&command.id);
            if let Some(item) = st.items.get_mut(&command.id) {
                item.status = if done {
                    WorkItemStatus::Done
                } else {
                    WorkItemStatus::Failed
                };
            }
            st.abort_judge(&command.id);
            if let Some(item) = st.items.get_mut(&command.id) {
                item.updated_at.clone_from(&at);
                if done {
                    item.reason = None;
                    push_event(
                        item,
                        make_event(&at, WorkItemEventKind::Status, Some("Bạn đánh dấu xong.")),
                    );
                } else {
                    item.reason = Some(reason::MARKED_FAILED.to_owned());
                    push_event(
                        item,
                        make_event(&at, WorkItemEventKind::Status, Some(reason::MARKED_FAILED)),
                    );
                }
            }
            st.remember(&command.request_id, "");
            st.commit();
            st.notify_settled(&command.id);
        }
        self.flush().await?;
        // A verdict of done may free the items that waited for this one.
        if done {
            self.reconcile_after_save().await;
        }
        Ok(Value::Null)
    }

    /// Removes an item nobody works on: a queued one never sent, or a finished one (done, failed).
    /// Its worktree goes with it when nothing in it is lost (clean, branch merged, no session in it);
    /// otherwise the delete is refused with what is in the way. `keepWorktree` drops only the card.
    pub(super) async fn cancel(self: &Arc<Self>, command: Cancel) -> Res<Value> {
        let (item_ref, worktree) = {
            let st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let item = st.require_item(&command.id)?;
            if !can_cancel(item.status) {
                return Err(State::refuse_status(item.status));
            }
            let waiters = st.open_waiters_of(&item.id);
            if !waiters.is_empty() {
                return Err(refuse("work_item_awaited", awaited_message(&waiters)));
            }
            let present = item
                .worktree
                .as_ref()
                .filter(|worktree| !item.worktree_removed && st.ports().worktree_exists(worktree));
            (st.items.item_ref(&item.id), present.cloned())
        };
        let Some(item_ref) = item_ref else {
            return Ok(Value::Null);
        };
        if let (Some(worktree), false) = (worktree, command.keep_worktree) {
            self.remove_worktree_of(&item_ref, &worktree).await?;
        }
        {
            let mut st = self.st();
            // The item may have been removed by another command while its worktree was removed.
            if !st.items.is_current(&item_ref) {
                return Ok(Value::Null);
            }
            st.held.remove(&command.id);
            st.items.remove(&command.id);
            st.remember(&command.request_id, "");
            st.commit();
        }
        self.flush().await?;
        Ok(Value::Null)
    }

    /// Removes the worktree of an item being deleted; refuses, naming the cause, when that would lose work.
    async fn remove_worktree_of(&self, item: &ItemRef, worktree: &WorkItemWorktree) -> Res<()> {
        let path = &worktree.path;
        let repo = {
            let st = self.st();
            let roster = st
                .ports()
                .panes()
                .panes
                .into_iter()
                .map(|pane| (pane.pane_id, pane.cwd));
            let sleeping = st
                .ports()
                .sleeping()
                .into_iter()
                .map(|pane| (pane.pane_id, pane.cwd));
            if let Some((pane, _)) = roster
                .chain(sleeping)
                .find(|(_, cwd)| is_inside_repo(cwd.as_deref(), path))
            {
                return Err(refuse(
                    "work_item_status",
                    format!(
                        "Phiên herdr {pane} còn mở (kể cả đang ngủ) trong worktree của việc này ({path}). Đóng phiên đó rồi bấm Xoá lại."
                    ),
                ));
            }
            st.repo_of(&item.id)
        };
        self.park_idle_squad_sessions_in(path).await?;
        let key = checkout_key(path);
        let live = self.core.ports.sessions().iter().any(|session| {
            session
                .cwd
                .as_deref()
                .is_some_and(|cwd| checkout_key(cwd) == key)
                && session.status != "parked"
                && observe_session_status(&session.status) != AgentObservation::Gone
        });
        if live {
            return Err(refuse("work_item_status", msg::WORKTREE_IN_USE));
        }
        match self
            .core
            .ports
            .remove_worktree(&repo, worktree)
            .await
            .map_err(Refusal::from)?
        {
            WorktreeRemoval::Removed => Ok(()),
            WorktreeRemoval::Dirty => Err(refuse(
                "work_item_status",
                format!(
                    "{} Gộp hoặc xoá tay {path} rồi xoá việc.",
                    msg::WORKTREE_DIRTY
                ),
            )),
            WorktreeRemoval::Unmerged => Err(refuse(
                "work_item_status",
                format!(
                    "{} Gộp hoặc xoá tay {path} rồi xoá việc.",
                    msg::WORKTREE_UNMERGED
                ),
            )),
        }
    }

    /// Parks the idle squad sessions working in a checkout, so a done item's worktree can go without
    /// waiting for the idle sweep. A busy or waiting session, or one the user opened, stays as it is.
    async fn park_idle_squad_sessions_in(&self, path: &str) -> Res<()> {
        let key = checkout_key(path);
        for session in self.core.ports.sessions() {
            let here = session
                .cwd
                .as_deref()
                .is_some_and(|cwd| checkout_key(cwd) == key);
            if session.status != "idle"
                || !here
                || !self.st().squad_session_ids.contains(&session.id)
            {
                continue;
            }
            self.core
                .ports
                .park(&session.id)
                .await
                .map_err(Refusal::from)?;
        }
        Ok(())
    }

    /// "board report": a note the agent writes about its own item, kept in the item's history. It
    /// changes no status: a note is what the agent says, and the judge still decides.
    pub(super) async fn note(self: &Arc<Self>, command: WithText) -> Res<Value> {
        {
            let mut st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            st.require_item(&command.id)?;
            let text = command.text.trim();
            if text.is_empty() {
                return Err(refuse("work_item_note", "Nội dung báo cáo trống."));
            }
            let at = st.iso();
            if let Some(item) = st.items.get_mut(&command.id) {
                item.updated_at.clone_from(&at);
                push_event(
                    item,
                    make_event(
                        &at,
                        WorkItemEventKind::Note,
                        Some(&format!("Agent báo: {text}")),
                    ),
                );
            }
            st.remember(&command.request_id, "");
            st.commit();
        }
        self.flush().await?;
        Ok(Value::Null)
    }

    /// "Chấm lại": judges again now, on the agent's result read afresh. Takes a review item, or one
    /// the judge sent back to the user. A conflict holds the judge until it clears.
    pub(super) async fn judge_again(self: &Arc<Self>, command: ById) -> Res<Value> {
        let (item_ref, pane) = {
            let mut st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let item = st.require_item(&command.id)?;
            let sent_back = item.status == WorkItemStatus::NeedsInput
                && item
                    .judge
                    .as_ref()
                    .is_some_and(|judge| judge.status == WorkItemJudgeStatus::Verdict);
            if item.status != WorkItemStatus::Review && !sent_back {
                return Err(refuse("work_item_status", msg::STATUS));
            }
            // Only a sent-back item still holds its pane, so the pane's last reply is still this item's.
            // A review item's pane may already run other work: its saved result stays.
            let pane = (sent_back && item.assignee.kind == WorkItemAssigneeKind::Herdr)
                .then(|| item.assignee.pane_id.clone())
                .flatten();
            let item_ref = st.items.item_ref(&item.id);
            st.remember(&command.request_id, "");
            (item_ref, pane)
        };
        let Some(item_ref) = item_ref else {
            return Ok(Value::Null);
        };
        let fresh = match pane {
            Some(pane) => self.read_result(&pane).await,
            None => None,
        };
        {
            let mut st = self.st();
            // The user may have marked or removed the item while its reply was read.
            let open = st.items.is_current(&item_ref)
                && st.items.get(&command.id).is_some_and(|item| {
                    matches!(
                        item.status,
                        WorkItemStatus::Review | WorkItemStatus::NeedsInput
                    )
                });
            if !open {
                return Ok(Value::Null);
            }
            let at = st.iso();
            let Some(item) = st.items.get_mut(&command.id) else {
                return Ok(Value::Null);
            };
            if fresh.is_some() {
                item.result = fresh;
            }
            if item.status == WorkItemStatus::NeedsInput {
                item.status = WorkItemStatus::Review;
                item.reason = Some(reason::REVIEW.to_owned());
                item.updated_at.clone_from(&at);
                push_event(
                    item,
                    make_event(&at, WorkItemEventKind::Status, Some("Bạn cho chấm lại.")),
                );
                st.commit();
            }
            st.start_judge(&command.id);
        }
        self.flush().await?;
        Ok(Value::Null)
    }

    /// Removes a done item's worktree once nothing in it is lost. Refused while a live session still
    /// works in it, or when the worktree is dirty or its branch is not merged. Never forced.
    pub(super) async fn clean_worktree(self: &Arc<Self>, command: ById) -> Res<Value> {
        let (worktree, repo) = {
            let st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let item = st.require_item(&command.id)?;
            match &item.worktree {
                Some(worktree) if item.status == WorkItemStatus::Done && !item.worktree_removed => {
                    (worktree.clone(), st.repo_of(&item.id))
                }
                _ => return Err(refuse("work_item_status", msg::NO_WORKTREE)),
            }
        };
        let key = checkout_key(&worktree.path);
        self.park_idle_squad_sessions_in(&worktree.path).await?;
        let sessions: Vec<_> = self
            .core
            .ports
            .sessions()
            .into_iter()
            .filter(|session| {
                session
                    .cwd
                    .as_deref()
                    .is_some_and(|cwd| checkout_key(cwd) == key)
            })
            .collect();
        let in_use = sessions.iter().any(|session| {
            session.status != "parked"
                && observe_session_status(&session.status) != AgentObservation::Gone
        });
        if in_use {
            return Err(refuse("work_item_status", msg::WORKTREE_IN_USE));
        }
        match self
            .core
            .ports
            .remove_worktree(&repo, &worktree)
            .await
            .map_err(Refusal::from)?
        {
            WorktreeRemoval::Removed => {}
            WorktreeRemoval::Dirty => return Err(refuse("work_item_status", msg::WORKTREE_DIRTY)),
            WorktreeRemoval::Unmerged => {
                return Err(refuse("work_item_status", msg::WORKTREE_UNMERGED));
            }
        }
        {
            let mut st = self.st();
            let at = st.iso();
            if let Some(item) = st.items.get_mut(&command.id) {
                item.worktree_removed = true;
                item.updated_at.clone_from(&at);
                push_event(
                    item,
                    make_event(&at, WorkItemEventKind::Note, Some(msg::WORKTREE_REMOVED)),
                );
            }
            // A parked session on the removed checkout can never run again, so the squad forgets it.
            let removed: Vec<&String> = sessions.iter().map(|session| &session.id).collect();
            st.squad_session_ids.retain(|id| !removed.contains(&id));
            st.squad_session_repos
                .retain(|(id, _)| !removed.contains(&id));
            st.remember(&command.request_id, "");
            st.commit();
        }
        self.flush().await?;
        Ok(Value::Null)
    }

    /// Replaces the wait list of a queued item. Only a queued item can change it. A save that fails
    /// puts the item back as it was, so the new list is never used.
    pub(super) async fn set_dependencies(self: &Arc<Self>, command: SetDependencies) -> Res<Value> {
        let before = {
            let mut st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let item = st.require_item(&command.id)?;
            if item.status != WorkItemStatus::Queued {
                return Err(State::refuse_status(item.status));
            }
            st.refuse_depends_on(Some(&command.id), &command.depends_on)?;
            let before = st.require_item(&command.id)?.clone();
            let sequences = st.sequences_of(&command.depends_on);
            let at = st.iso();
            let note = st.wait_note(&command.depends_on);
            if let Some(item) = st.items.get_mut(&command.id) {
                item.depends_on.clone_from(&command.depends_on);
                item.wait_sequences = sequences;
                item.updated_at.clone_from(&at);
                push_event(item, make_event(&at, WorkItemEventKind::Note, Some(&note)));
            }
            st.remember(&command.request_id, "");
            before
        };
        self.commit_or_restore(before, &command.request_id).await?;
        self.reconcile_after_save().await;
        Ok(Value::Null)
    }

    /// Saves the role note for a herdr pane or an omp session. An empty description clears it.
    pub(super) async fn set_role(self: &Arc<Self>, command: SetRole) -> Res<Value> {
        {
            let mut st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let agent = parse_assignee(&command.agent)
                .filter(|agent| {
                    !matches!(
                        agent.kind,
                        WorkItemAssigneeKind::NewSession | WorkItemAssigneeKind::Auto
                    )
                })
                .ok_or_else(|| refuse("assignee_invalid", msg::ASSIGNEE_INVALID))?;
            if command.description.chars().count() > ROLE_DESCRIPTION_MAX_CHARS {
                return Err(refuse("role_invalid", msg::ROLE_INVALID));
            }
            let key = assignee_key(&agent);
            let description = command.description.trim().to_owned();
            st.roles.retain(|role| assignee_key(&role.agent) != key);
            if !description.is_empty() {
                let updated_at = st.iso();
                st.roles.push(AgentRole {
                    agent,
                    description,
                    updated_at,
                });
            }
            st.remember(&command.request_id, "");
            st.commit();
        }
        self.flush().await?;
        Ok(Value::Null)
    }

    /// Saves the folder's squad settings. Idempotent by request id. Raising a limit may let waiting
    /// items start, so the pass runs once the change is on disk.
    pub(super) async fn set_settings(self: &Arc<Self>, command: SetSettings) -> Res<Value> {
        {
            let mut st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            if !is_squad_settings(&command.settings) {
                return Err(refuse("settings_invalid", msg::SETTINGS_INVALID));
            }
            st.settings = parse_squad_settings(Some(&command.settings));
            st.remember(&command.request_id, "");
            st.commit();
        }
        self.flush().await?;
        self.st().apply_runtime_limits();
        self.reconcile_after_save().await;
        Ok(Value::Null)
    }

    /// Returns an archived item to the board and persists the restoration timestamp.
    pub(super) async fn restore(self: &Arc<Self>, id: &str) -> Res<Value> {
        {
            let mut st = self.st();
            let archived = st.items.get(id).is_some_and(|item| st.is_archived(item));
            if !archived {
                return Err(refuse(
                    "work_item_not_found",
                    "Không tìm thấy việc đã lưu trữ.",
                ));
            }
            let at = st.iso();
            if let Some(item) = st.items.get_mut(id) {
                item.restored_at = Some(at);
            }
            st.commit();
        }
        self.flush().await?;
        Ok(Value::Null)
    }

    /// The settings panel's Claude Code check: uses the status cached for up to 60 s, then publishes it.
    pub(super) async fn check_claude(&self) -> Res<Value> {
        self.core.ports.claude_check(false).await;
        self.st().commit();
        Ok(Value::Null)
    }
}

#[allow(dead_code)]
fn _unused(_: WorkItemJudgeVerdict) -> Refusal {
    plain("")
}
