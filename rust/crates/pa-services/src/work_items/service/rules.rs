//! The rules that change items without waiting on a port: checks on what the board sends, new
//! items, and the moves between statuses.

use std::collections::HashMap;

use pa_domain::company::work_items::catalog::find_agent;
use pa_domain::company::work_items::graph::{
    WORK_ITEM_ACCEPTANCE_MAX_CHARS, WORK_ITEM_PRIORITY_DEFAULT, check_depends_on,
    is_work_item_priority,
};
use pa_domain::company::work_items::js::{clip, js_trim, json_integer, utf16_len};
use pa_domain::company::work_items::model::{
    AgentObservation, SQUAD_SESSIONS_KEPT, StoredWorkItem, WORK_ITEM_AREA_MAX_CHARS,
    WORK_ITEM_AREAS_MAX, WORK_ITEM_HISTORY_MAX, WORK_ITEM_REASON_MAX_CHARS, make_event,
    normalize_areas, normalize_assignee, observe_session_status, occupies_agent, reason,
    refuse_text, to_work_item,
};
use pa_domain::company::work_items::scheduler::checkout_key;
use pa_protocol::messages::{
    WorkItemAssignee, WorkItemAssigneeKind, WorkItemBlocker, WorkItemEvent, WorkItemEventKind,
    WorkItemStatus,
};
use serde_json::Value;

use super::args::{Draft, FieldsInput, is_item_role, parse_assignee};
use super::errors::{Res, depends_refusal, msg, refuse, text_refusal};
use super::state::{State, WorkItemFields};
use super::timers::TimerKind;
use super::{GRACE_MS, HOLD_RETRY_MS};

/// Adds an event to an item's history, keeping the newest `WORK_ITEM_HISTORY_MAX`.
pub(super) fn push_event(item: &mut StoredWorkItem, event: WorkItemEvent) {
    item.history.push(event);
    let extra = item.history.len().saturating_sub(WORK_ITEM_HISTORY_MAX);
    item.history.drain(..extra);
}

/// Sets the item's repo, role, areas and agent to exactly these fields; an absent one is cleared.
pub(super) fn apply_fields(item: &mut StoredWorkItem, fields: &WorkItemFields) {
    item.repo.clone_from(&fields.repo);
    item.role = fields.role;
    item.areas.clone_from(&fields.areas);
    item.agent.clone_from(&fields.agent);
}

impl State {
    pub(super) fn require_item(&self, id: &str) -> Res<&StoredWorkItem> {
        self.items
            .get(id)
            .ok_or_else(|| refuse("work_item_not_found", msg::NOT_FOUND))
    }

    /// Why an item's status refuses a command.
    pub(super) fn refuse_status(status: WorkItemStatus) -> super::errors::Refusal {
        if occupies_agent(status) {
            refuse("work_item_busy", msg::BUSY)
        } else {
            refuse("work_item_status", msg::STATUS)
        }
    }

    // --- checks ---------------------------------------------------------------------------------

    /// Checks one draft and returns its assignee and item fields, normalized.
    pub(super) fn validate_draft(&self, draft: &Draft) -> Res<(WorkItemAssignee, WorkItemFields)> {
        if let Some(refusal) = refuse_text(&draft.text) {
            return Err(text_refusal(refusal));
        }
        let assignee = parse_assignee(&draft.assignee)
            .ok_or_else(|| refuse("assignee_invalid", msg::ASSIGNEE_INVALID))?;
        self.assert_reachable(&assignee)?;
        self.validate_extras(draft)?;
        let fields = self.prepare_fields(&draft.fields)?;
        Ok((assignee, fields))
    }

    /// Checks the priority, criteria, and wait list a draft carries.
    fn validate_extras(&self, draft: &Draft) -> Res<()> {
        if let Some(priority) = &draft.priority
            && !is_work_item_priority(priority)
        {
            return Err(refuse("priority_invalid", msg::PRIORITY_INVALID));
        }
        let acceptance = draft.acceptance.as_deref().map_or("", js_trim);
        if acceptance.chars().count() > WORK_ITEM_ACCEPTANCE_MAX_CHARS {
            return Err(refuse("acceptance_too_long", msg::ACCEPTANCE_TOO_LONG));
        }
        self.refuse_depends_on(None, &draft.depends_on)
    }

    /// Checks the repo, role, areas and agent an item names, and returns them normalized.
    pub(super) fn prepare_fields(&self, input: &FieldsInput) -> Res<WorkItemFields> {
        let repo = input.repo.as_deref().map_or("", js_trim);
        let agent = input.agent.as_deref().map_or("", js_trim);
        let areas = normalize_areas(input.areas.iter().map(String::as_str));
        if areas.len() > WORK_ITEM_AREAS_MAX
            || areas
                .iter()
                .any(|area| utf16_len(area) > WORK_ITEM_AREA_MAX_CHARS)
        {
            return Err(refuse("areas_invalid", msg::AREAS_INVALID));
        }
        let role = match &input.role {
            None => None,
            Some(value) => Some(
                is_item_role(value)
                    .ok_or_else(|| refuse("item_role_invalid", msg::ITEM_ROLE_INVALID))?,
            ),
        };
        let mut fields = WorkItemFields {
            role,
            areas,
            ..WorkItemFields::default()
        };
        if !repo.is_empty() {
            let key = checkout_key(repo);
            let found = self
                .catalog
                .repos
                .iter()
                .find(|entry| checkout_key(entry) == key);
            fields.repo = Some(
                found
                    .ok_or_else(|| refuse("repo_invalid", msg::REPO_INVALID))?
                    .clone(),
            );
        }
        if !agent.is_empty() {
            if find_agent(&self.catalog.agents, agent).is_none() {
                return Err(refuse("agent_unknown", msg::AGENT_UNKNOWN));
            }
            fields.agent = Some(agent.to_owned());
        }
        Ok(fields)
    }

    /// Refuses a wait list the core check rejects, reading stored items' waits.
    pub(super) fn refuse_depends_on(
        &self,
        self_id: Option<&str>,
        depends_on: &[String],
    ) -> Res<()> {
        let refusal = check_depends_on(self_id, depends_on, |id| {
            self.items.get(id).map(|item| item.depends_on.as_slice())
        });
        refusal.map_or(Ok(()), |refusal| Err(depends_refusal(refusal)))
    }

    /// `refuseDependsOn` for a batch: a wait may name an item of the batch (by the id minted for it).
    pub(super) fn refuse_batch_depends_on(
        &self,
        self_id: &str,
        depends_on: &[String],
        batch: &HashMap<String, Vec<String>>,
    ) -> Res<()> {
        let refusal = check_depends_on(Some(self_id), depends_on, |id| {
            batch
                .get(id)
                .map(Vec::as_slice)
                .or_else(|| self.items.get(id).map(|item| item.depends_on.as_slice()))
        });
        refusal.map_or(Ok(()), |refusal| Err(depends_refusal(refusal)))
    }

    /// Refuses an assignee the board cannot reach right now. New sessions and auto items are always
    /// reachable: a new session opens when it starts, and an auto item picks its agent then.
    pub(super) fn assert_reachable(&self, assignee: &WorkItemAssignee) -> Res<()> {
        match assignee.kind {
            WorkItemAssigneeKind::Herdr => {
                let roster = self.ports().panes();
                if !roster.available {
                    return Err(refuse("herdr_unavailable", msg::HERDR_UNAVAILABLE));
                }
                let known = roster
                    .panes
                    .iter()
                    .any(|pane| Some(pane.pane_id.as_str()) == assignee.pane_id.as_deref());
                if !known {
                    return Err(refuse("assignee_unknown", msg::PANE_UNKNOWN));
                }
                Ok(())
            }
            WorkItemAssigneeKind::Session => {
                let sessions = self.ports().sessions();
                let session = sessions
                    .iter()
                    .find(|entry| Some(entry.id.as_str()) == assignee.session_id.as_deref());
                match session {
                    Some(session)
                        if observe_session_status(&session.status) != AgentObservation::Gone =>
                    {
                        Ok(())
                    }
                    _ => Err(refuse("assignee_unknown", msg::SESSION_UNKNOWN)),
                }
            }
            _ => Ok(()),
        }
    }

    // --- new items and moves --------------------------------------------------------------------

    /// Adds a new queued item under `id`. Nothing is sent here; the pass decides when.
    pub(super) fn add_item(
        &mut self,
        draft: &Draft,
        assignee: &WorkItemAssignee,
        id: &str,
        depends_on: &[String],
        fields: &WorkItemFields,
        squad_run_id: Option<&str>,
    ) {
        let at = self.iso();
        let text = js_trim(&draft.text).to_owned();
        let acceptance = draft.acceptance.as_deref().map_or("", js_trim).to_owned();
        let priority = draft
            .priority
            .as_ref()
            .and_then(json_integer)
            .unwrap_or(WORK_ITEM_PRIORITY_DEFAULT);
        let item = StoredWorkItem {
            id: id.to_owned(),
            assignee: normalize_assignee(assignee),
            status: WorkItemStatus::Queued,
            sequence: self.next_sequence,
            priority,
            depends_on: depends_on.to_vec(),
            wait_sequences: self.sequences_of(depends_on),
            reason: Some(reason::QUEUED.to_owned()),
            created_at: at.clone(),
            updated_at: at.clone(),
            history: vec![
                make_event(&at, WorkItemEventKind::Created, None),
                make_event(&at, WorkItemEventKind::Queued, None),
            ],
            pending_prompt: self.prompt_for(
                &text,
                Some(&acceptance),
                fields.agent.as_deref(),
                assignee,
            ),
            acceptance: (!acceptance.is_empty()).then_some(acceptance),
            dispatched_at: None,
            result: None,
            squad_run_id: squad_run_id.map(str::to_owned),
            repo: fields.repo.clone(),
            role: fields.role,
            areas: fields.areas.clone(),
            agent: fields.agent.clone(),
            worktree: None,
            judge: None,
            judge_evidence_asked: false,
            worktree_removed: false,
            delivery: None,
            cloud: None,
            in_place: draft.in_place,
            claude_run: None,
            agy_run: None,
            claude_run_id: None,
            restored_at: None,
            claude_run_pid: None,
            text,
        };
        self.next_sequence += 1;
        self.items.insert(item);
    }

    /// Puts an item back in its assignee's queue, owing `prompt` to the agent.
    pub(super) fn requeue(
        &mut self,
        id: &str,
        prompt: String,
        kind: WorkItemEventKind,
        message: &str,
    ) {
        let at = self.iso();
        self.observed_busy.remove(id);
        let sequence = self.next_sequence;
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        item.status = WorkItemStatus::Queued;
        item.sequence = sequence;
        item.pending_prompt = prompt;
        item.reason = Some(reason::QUEUED.to_owned());
        item.updated_at.clone_from(&at);
        item.result = None;
        item.dispatched_at = None;
        push_event(item, make_event(&at, kind, Some(message)));
        push_event(item, make_event(&at, WorkItemEventKind::Queued, None));
        self.next_sequence += 1;
    }

    /// Moves an item to `status` with its reason and a history line, then commits.
    pub(super) fn set_status(
        &mut self,
        id: &str,
        status: WorkItemStatus,
        why: Option<&str>,
        message: &str,
    ) {
        let at = self.iso();
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        item.status = status;
        item.updated_at.clone_from(&at);
        item.reason = why.map(str::to_owned);
        push_event(
            item,
            make_event(&at, WorkItemEventKind::Status, Some(message)),
        );
        self.commit();
    }

    /// Fails an item with `why` (and `message` for its history; the reason itself by default).
    pub(super) fn fail(&mut self, id: &str, why: &str, message: Option<&str>) {
        let at = self.iso();
        self.observed_busy.remove(id);
        self.held.remove(id);
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        item.status = WorkItemStatus::Failed;
        self.abort_judge(id);
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        item.updated_at.clone_from(&at);
        item.reason = Some(clip(why, WORK_ITEM_REASON_MAX_CHARS));
        push_event(
            item,
            make_event(&at, WorkItemEventKind::Status, Some(message.unwrap_or(why))),
        );
        self.core
            .again
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.commit();
        self.notify_settled(id);
    }

    /// Moves a running item to review with its result, then checks conflicts and judges it when
    /// autoJudge is on. A compact squad item is done at once: the squad reads its result.
    pub(super) fn move_to_review(&mut self, id: &str, result: Option<String>, message: &str) {
        let at = self.iso();
        self.observed_busy.remove(id);
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let compact = item
            .squad_run_id
            .as_deref()
            .is_some_and(|run| self.core.ports.is_compact_squad_proposal(run));
        item.updated_at.clone_from(&at);
        item.result = result;
        if compact {
            item.status = WorkItemStatus::Done;
            item.reason = None;
        } else {
            item.status = WorkItemStatus::Review;
            item.reason = Some(reason::REVIEW.to_owned());
        }
        push_event(
            item,
            make_event(&at, WorkItemEventKind::Status, Some(message)),
        );
        self.core
            .again
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.commit();
        self.notify_settled(id);
        if compact {
            self.core.schedule_reconcile();
        } else {
            self.judge_after_review(id);
        }
    }

    /// Tells the settled listener about an item that reached review, failed, or was marked done.
    pub(super) fn notify_settled(&self, id: &str) {
        if let Some(item) = self.items.get(id) {
            let settled = serde_json::to_value(to_work_item(item)).unwrap_or(Value::Null);
            self.core.ports.item_settled(settled);
        }
    }

    /// Keeps a ready item queued with the reason it cannot start yet, and schedules another pass.
    pub(super) fn hold(&mut self, id: &str, blocker: WorkItemBlocker) {
        let changed = self
            .held
            .get(id)
            .is_none_or(|before| before.kind != blocker.kind || before.detail != blocker.detail);
        self.held.insert(id.to_owned(), blocker);
        if changed {
            self.publish_state();
        }
        self.schedule_hold_retry();
    }

    /// Runs another pass after the hold delay, unless one is already scheduled.
    fn schedule_hold_retry(&mut self) {
        if self.hold_retry_pending {
            return;
        }
        self.hold_retry_pending = true;
        self.core.hub.arm(HOLD_RETRY_MS, TimerKind::HoldRetry);
    }

    /// Re-checks the pass once the grace window after a dispatch has passed.
    pub(super) fn schedule_grace_check(&self) {
        self.core.hub.arm(GRACE_MS, TimerKind::Grace);
    }

    /// Remembers a session the squad opened for `repo`, keeping the newest `SQUAD_SESSIONS_KEPT`.
    pub(super) fn record_squad_session(&mut self, session_id: &str, repo: &str) {
        self.squad_session_ids.retain(|id| id != session_id);
        self.squad_session_ids.push(session_id.to_owned());
        let extra = self
            .squad_session_ids
            .len()
            .saturating_sub(SQUAD_SESSIONS_KEPT);
        self.squad_session_ids.drain(..extra);
        match self
            .squad_session_repos
            .iter_mut()
            .find(|(id, _)| id == session_id)
        {
            Some(entry) => repo.clone_into(&mut entry.1),
            None => self
                .squad_session_repos
                .push((session_id.to_owned(), repo.to_owned())),
        }
        let kept = &self.squad_session_ids;
        self.squad_session_repos.retain(|(id, _)| kept.contains(id));
    }
}
