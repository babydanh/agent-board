//! The folder's state: what the service holds, how it is published and saved, and how an item
//! reaches the board (`wire`) with the scheduler's view of it.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use pa_domain::company::work_items::archive::{ArchivableWorkItem, is_archived_work_item};
use pa_domain::company::work_items::catalog::{bundled_agents, find_agent};
use pa_domain::company::work_items::conflict::ConflictReport;
use pa_domain::company::work_items::dispatch_prompt::{
    DispatchPromptParts, PromptEngine, compose_dispatch_prompt,
};
use pa_domain::company::work_items::graph::{
    DependencyState, blocker_of, blocker_reason, compare_queue, dependencies_done,
};
use pa_domain::company::work_items::js::{locale_compare, to_iso_string};
use pa_domain::company::work_items::model::{
    AgentObservation, StoredWorkItem, WORK_ITEM_FINISHED_KEEP, WorkItemsFile, assignee_key,
    is_finished, observe_assignee_session, observe_herdr_status, observe_session_status,
    occupies_agent, status_name, to_work_item,
};
use pa_domain::company::work_items::scheduler::{
    SchedulerContext, SchedulerDecision, SchedulerHold, SchedulerItem, SchedulerMember,
    decide_start, role_from_name,
};
use pa_domain::company::work_items::settings::{GIB, squad_settings_default};
use pa_protocol::messages::{
    AgentRole, CompanyRole, CompanyWorkItemsMessage, SquadSettings, WorkItem, WorkItemAssignee,
    WorkItemAssigneeKind, WorkItemBlocker, WorkItemCloudIssue, WorkItemConflicts, WorkItemStatus,
};
use serde_json::{Value, json};

use super::items::{ItemRef, Items};
use super::timers::{TimerHub, TimerKind, Tracker, Writer};
use super::{Abort, Catalog, Ports, RUN_PROGRESS_MS, RosterView, SessionView, WorkItemService};

/// What every part of the service shares and never swaps.
pub(super) struct Core {
    pub me: Weak<WorkItemService>,
    pub ports: Arc<dyn Ports>,
    pub workspace: String,
    pub hub: Arc<TimerHub>,
    pub track: Arc<Tracker>,
    pub writer: Arc<Writer>,
    /// Node's `again`: the running pass runs once more.
    pub again: AtomicBool,
    pub disposed: AtomicBool,
    /// Whether a progress pass is already scheduled for CLI output.
    pub claude_notify_pending: AtomicBool,
}

impl Core {
    /// Runs a task of the service (tracked, so `idle` waits for it).
    pub(super) fn spawn<F, Fut>(&self, make: F)
    where
        F: FnOnce(Arc<WorkItemService>) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        if let Some(service) = self.me.upgrade() {
            self.track.spawn(make(service));
        }
    }

    /// Node's `scheduleReconcile`.
    pub(super) fn schedule_reconcile(&self) {
        if let Some(service) = self.me.upgrade() {
            service.kick();
        }
    }

    pub(super) fn is_disposed(&self) -> bool {
        self.disposed.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// The folder's herdr and session views, read together for a scheduling decision or a snapshot.
pub(super) struct FolderView {
    pub roster: RosterView,
    pub sessions: Vec<SessionView>,
}

/// The item fields after checks: a repo from the folder's list, a role, normalized areas, a known agent.
#[derive(Debug, Clone, Default)]
pub(super) struct WorkItemFields {
    pub repo: Option<String>,
    pub role: Option<CompanyRole>,
    pub areas: Vec<String>,
    pub agent: Option<String>,
}

/// Everything the service holds that changes.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one fact or one armed timer"
)]
pub(super) struct State {
    pub core: Arc<Core>,
    pub items: Items,
    pub roles: Vec<AgentRole>,
    pub revision: i64,
    pub next_sequence: i64,
    pub settings: SquadSettings,
    /// Sessions the squad opened, oldest first.
    pub squad_session_ids: Vec<String>,
    /// The repo each squad-opened session was opened for.
    pub squad_session_repos: Vec<(String, String)>,
    pub catalog: Catalog,
    /// Items the agent was seen working on, so its return to free means it finished.
    pub observed_busy: HashSet<String>,
    /// Items whose prompt is still being sent.
    pub sending: HashSet<String>,
    /// A herdr agent's last reply when its item was sent.
    pub reply_at_send: HashMap<String, String>,
    /// Answers to recent commands by request id; the work item id for a create, '' otherwise.
    pub answers: Vec<(String, String)>,
    pub delivery_timer: Option<u64>,
    pub last_fetch: HashMap<String, i64>,
    pub fetched_at: HashMap<String, String>,
    /// Items held with the reason their attempted start is waiting.
    pub held: HashMap<String, WorkItemBlocker>,
    /// Starts selected items once; queued items here reserve their scheduler slots.
    pub in_flight: Vec<(String, SchedulerDecision)>,
    pub hold_retry_pending: bool,
    /// A publish of run progress is armed.
    pub run_progress_pending: bool,
    /// Judge turns in flight by item id: the run that may still apply, and the handle that aborts it.
    pub judge_runs: HashMap<String, (u64, Abort)>,
    pub judge_seq: u64,
    pub conflict_reports: HashMap<String, ConflictReport>,
    pub conflict_refreshing: bool,
    pub last_conflict_at: Option<i64>,
    pub idle_since: HashMap<String, i64>,
    pub maintenance_scheduled: bool,
    pub agy_run_ids: HashMap<String, String>,
    pub cloud_issues: Vec<WorkItemCloudIssue>,
    pub cloud_issue_fetched_at: Option<i64>,
}

/// Live items are the ones still owed work: waiting for an agent, or holding one.
pub(super) fn is_live(item: &StoredWorkItem) -> bool {
    item.status == WorkItemStatus::Queued || occupies_agent(item.status)
}

/// Whether the assignee is one the service observes as an agent (a herdr pane or an omp session).
pub(super) fn is_observed(kind: WorkItemAssigneeKind) -> bool {
    matches!(
        kind,
        WorkItemAssigneeKind::Herdr | WorkItemAssigneeKind::Session
    )
}

impl State {
    pub(super) fn new(core: Arc<Core>) -> Self {
        Self {
            core,
            items: Items::default(),
            roles: Vec::new(),
            revision: 0,
            next_sequence: 0,
            settings: squad_settings_default(),
            squad_session_ids: Vec::new(),
            squad_session_repos: Vec::new(),
            catalog: Catalog {
                repos: Vec::new(),
                agents: bundled_agents(),
                claude_agents: Vec::new(),
            },
            observed_busy: HashSet::new(),
            sending: HashSet::new(),
            reply_at_send: HashMap::new(),
            answers: Vec::new(),
            delivery_timer: None,
            last_fetch: HashMap::new(),
            fetched_at: HashMap::new(),
            held: HashMap::new(),
            in_flight: Vec::new(),
            hold_retry_pending: false,
            run_progress_pending: false,
            judge_runs: HashMap::new(),
            judge_seq: 0,
            conflict_reports: HashMap::new(),
            conflict_refreshing: false,
            last_conflict_at: None,
            idle_since: HashMap::new(),
            maintenance_scheduled: false,
            agy_run_ids: HashMap::new(),
            cloud_issues: Vec::new(),
            cloud_issue_fetched_at: None,
        }
    }

    pub(super) fn ports(&self) -> &Arc<dyn Ports> {
        &self.core.ports
    }

    pub(super) fn workspace(&self) -> &str {
        &self.core.workspace
    }

    pub(super) fn now(&self) -> i64 {
        self.core.ports.now()
    }

    pub(super) fn iso(&self) -> String {
        to_iso_string(self.now())
    }

    // --- persistence and publishing -------------------------------------------------------

    /// Persists and publishes the current state. Persistence runs in order, one write at a time.
    pub(super) fn commit(&mut self) {
        self.revision += 1;
        self.prune();
        let file = self.to_file();
        self.publish_state();
        self.core
            .writer
            .push(file, &self.core.ports, &self.core.track);
    }

    /// `ports.publish(this.snapshot())`: the folder's state as the wire carries it.
    pub(super) fn publish_state(&self) {
        self.core.ports.publish(self.state_json());
    }

    /// Publishes what running sessions report, at most once each `RUN_PROGRESS_MS`: the
    /// state is large, so it is not even built for each report.
    pub(super) fn publish_run_progress(&mut self) {
        if std::mem::replace(&mut self.run_progress_pending, true) {
            return;
        }
        self.core.hub.arm(RUN_PROGRESS_MS, TimerKind::RunProgress);
    }

    /// `{message, archived, settings}`.
    pub(super) fn state_json(&self) -> Value {
        let mut message = serde_json::to_value(self.snapshot()).unwrap_or(Value::Null);
        message["type"] = json!("companyWorkItems");
        json!({
            "message": message,
            "archived": self.archived_items(),
            "settings": self.settings,
        })
    }

    fn to_file(&self) -> WorkItemsFile {
        WorkItemsFile {
            revision: self.revision,
            next_sequence: self.next_sequence,
            items: self.items.iter().cloned().collect(),
            roles: self.roles.clone(),
            settings: self.settings.clone(),
            squad_session_ids: self.squad_session_ids.clone(),
            squad_session_repos: self.squad_session_repos.clone(),
        }
    }

    /// Keeps the newest finished items. Live items are never pruned, and neither is a finished item
    /// that a live one still waits for, so that wait can still be read.
    fn prune(&mut self) {
        let awaited: HashSet<String> = self
            .items
            .iter()
            .filter(|item| !is_finished(item.status))
            .flat_map(|item| item.depends_on.iter().cloned())
            .collect();
        let mut finished: Vec<(String, String)> = self
            .items
            .iter()
            .filter(|item| is_finished(item.status))
            .map(|item| (item.id.clone(), item.updated_at.clone()))
            .collect();
        finished.sort_by(|a, b| locale_compare(&b.1, &a.1));
        let mut kept = 0;
        for (id, _) in finished {
            if kept < WORK_ITEM_FINISHED_KEEP || awaited.contains(&id) {
                kept += 1;
            } else {
                self.items.remove(&id);
            }
        }
    }

    // --- request memory -------------------------------------------------------------------

    pub(super) fn replay(&self, request_id: &str) -> Option<&str> {
        self.answers
            .iter()
            .find(|(id, _)| id == request_id)
            .map(|(_, answer)| answer.as_str())
    }

    pub(super) fn remember(&mut self, request_id: &str, work_item_id: &str) {
        if let Some(entry) = self.answers.iter_mut().find(|(id, _)| id == request_id) {
            work_item_id.clone_into(&mut entry.1);
            return;
        }
        if self.answers.len() >= super::REQUEST_MEMORY_MAX {
            self.answers.remove(0);
        }
        self.answers
            .push((request_id.to_owned(), work_item_id.to_owned()));
    }

    pub(super) fn forget(&mut self, request_id: &str) {
        self.answers.retain(|(id, _)| id != request_id);
    }

    // --- views ------------------------------------------------------------------------------

    /// The folder's herdr and session views as they stand now.
    pub(super) fn view(&self) -> FolderView {
        FolderView {
            roster: self.core.ports.panes(),
            sessions: self.core.ports.sessions(),
        }
    }

    pub(super) fn is_archived(&self, item: &StoredWorkItem) -> bool {
        is_archived_work_item(
            &ArchivableWorkItem {
                status: status_name(item.status),
                updated_at: &item.updated_at,
                restored_at: item.restored_at.as_deref(),
            },
            self.now(),
        )
    }

    pub(super) fn sorted_items(&self) -> Vec<&StoredWorkItem> {
        let mut items: Vec<&StoredWorkItem> = self.items.iter().collect();
        items.sort_by_key(|item| item.sequence);
        items
    }

    /// The folder's full state, as the board receives it.
    pub(super) fn snapshot(&self) -> CompanyWorkItemsMessage {
        let view = self.view();
        let items = self
            .sorted_items()
            .into_iter()
            .filter(|item| !self.is_archived(item))
            .map(|item| self.wire(item, &view))
            .collect();
        let mut paths = vec![self.workspace().to_owned()];
        paths.extend(self.catalog.repos.iter().cloned());
        let parked = self
            .squad_session_ids
            .iter()
            .filter(|id| {
                view.sessions
                    .iter()
                    .any(|s| &s.id == *id && s.status == "parked")
            })
            .cloned()
            .collect();
        CompanyWorkItemsMessage {
            workspace_path: self.workspace().to_owned(),
            revision: self.revision,
            items,
            cloud_issues: Some(self.cloud_issues.clone()),
            roles: self.roles.clone(),
            settings: self.settings.clone(),
            claude_status: serde_json::from_value(self.core.ports.claude_status()).ok(),
            claude_mcp_servers: self.core.ports.claude_mcp_names(&paths),
            parked_session_ids: Some(parked),
            repos: self.catalog.repos.clone(),
            agents: self.catalog.agents.clone(),
        }
    }

    /// Archived items as the board would otherwise receive them.
    pub(super) fn archived_items(&self) -> Vec<WorkItem> {
        let view = self.view();
        self.sorted_items()
            .into_iter()
            .filter(|item| self.is_archived(item))
            .map(|item| self.wire(item, &view))
            .collect()
    }

    /// One item as the board receives it: a queued item carries what it waits on, or why it cannot start.
    pub(super) fn wire(&self, item: &StoredWorkItem, view: &FolderView) -> WorkItem {
        let mut wire = to_work_item(item);
        if let Some(report) = self.conflict_reports.get(&item.id) {
            wire.conflicts = Some(WorkItemConflicts {
                sequences: report.sequences.clone(),
                main: report.main,
            });
        }
        if item.status != WorkItemStatus::Queued {
            return wire;
        }
        // Agents are judged by the scheduler below; the dependency check never reads them.
        let blocker = blocker_of(
            &item.depends_on,
            |id| self.dependency_state(item, id),
            false,
        );
        if let Some(blocker) = blocker {
            wire.reason = Some(blocker_reason(&blocker));
            wire.blocker = Some(blocker);
            return wire;
        }
        let held = self.held.get(&item.id);
        if !self.in_flight_contains(&item.id) {
            let decision = decide_start(&self.scheduler_item(item), &self.scheduler_context(view));
            if let SchedulerDecision::Wait { blocker, reason } = decision {
                wire.blocker = Some(blocker);
                wire.reason = Some(reason);
                return wire;
            }
        }
        if let Some(held) = held {
            wire.reason = Some(blocker_reason(held));
            wire.blocker = Some(held.clone());
        }
        wire
    }

    pub(super) fn in_flight_contains(&self, id: &str) -> bool {
        self.in_flight.iter().any(|(held, _)| held == id)
    }

    /// What the queue knows about one dependency: its status, or failed at its last #n once it is gone.
    pub(super) fn dependency_state(&self, item: &StoredWorkItem, id: &str) -> DependencyState {
        match self.items.get(id) {
            Some(dependency) => DependencyState {
                status: dependency.status,
                sequence: dependency.sequence,
            },
            None => DependencyState {
                status: WorkItemStatus::Failed,
                sequence: item
                    .wait_sequences
                    .iter()
                    .find(|(wait, _)| wait == id)
                    .map_or(0, |(_, sequence)| *sequence),
            },
        }
    }

    /// Whether every item the queued item waits for is done, so the pass may send it.
    pub(super) fn is_ready(&self, item: &StoredWorkItem) -> bool {
        dependencies_done(&item.depends_on, |id| self.dependency_state(item, id))
    }

    /// Whether an agent may edit the work: a read-only agent takes no area or checkout lock.
    pub(super) fn is_read_only(&self, agent: Option<&str>) -> bool {
        agent
            .is_some_and(|name| find_agent(&self.catalog.agents, name).is_some_and(|a| a.read_only))
    }

    /// The scheduler's view of one item. Explicit agents carry their member key.
    pub(super) fn scheduler_item(&self, item: &StoredWorkItem) -> SchedulerItem {
        SchedulerItem {
            sequence: item.sequence,
            kind: item.assignee.kind,
            member_key: is_observed(item.assignee.kind).then(|| assignee_key(&item.assignee)),
            repo: item
                .repo
                .clone()
                .unwrap_or_else(|| self.workspace().to_owned()),
            role: item.role,
            read_only: self.is_read_only(item.agent.as_deref()),
            areas: item.areas.clone(),
            in_place: item.in_place,
            agent: item.agent.clone(),
        }
    }

    fn hold_of(
        &self,
        item: &StoredWorkItem,
        member_key: String,
        checkout: Option<String>,
    ) -> SchedulerHold {
        SchedulerHold {
            member_key,
            sequence: item.sequence,
            read_only: self.is_read_only(item.agent.as_deref()),
            areas: item.areas.clone(),
            repo: item
                .repo
                .clone()
                .unwrap_or_else(|| self.workspace().to_owned()),
            checkout,
        }
    }

    /// Everything a scheduling decision reads, gathered from the views, the items, the settings and memory.
    pub(super) fn scheduler_context(&self, view: &FolderView) -> SchedulerContext {
        let members = self.members(view);
        let checkouts: HashMap<&str, Option<&String>> = members
            .iter()
            .map(|m| (m.key.as_str(), m.cwd.as_ref()))
            .collect();
        let mut holds = Vec::new();
        for item in self.items.iter().filter(|item| occupies_agent(item.status)) {
            let key = assignee_key(&item.assignee);
            let checkout = if item.in_place {
                item.repo.clone()
            } else {
                checkouts.get(key.as_str()).copied().flatten().cloned()
            };
            holds.push(self.hold_of(item, key, checkout));
        }
        for (id, _) in &self.in_flight {
            let Some(item) = self
                .items
                .get(id)
                .filter(|i| i.status == WorkItemStatus::Queued)
            else {
                continue;
            };
            let checkout = if item.in_place {
                item.repo.clone()
            } else {
                None
            };
            holds.push(self.hold_of(item, format!("preparing:{id}"), checkout));
        }
        let open = self
            .squad_session_ids
            .iter()
            .filter(|id| {
                view.sessions.iter().any(|s| {
                    &s.id == *id && observe_session_status(&s.status) != AgentObservation::Gone
                }) || view.roster.panes.iter().any(|pane| &pane.pane_id == *id)
            })
            .count();
        let preparing = self
            .in_flight
            .iter()
            .filter(|(id, decision)| {
                matches!(decision, SchedulerDecision::Open { .. })
                    && self.items.get(id).is_some_and(|i| {
                        i.status == WorkItemStatus::Queued
                            && i.assignee.kind != WorkItemAssigneeKind::Session
                    })
            })
            .count();
        let settings = &self.settings;
        SchedulerContext {
            members,
            holds,
            max_parallel: settings.max_parallel,
            max_per_repo: settings.max_per_repo.unwrap_or(4),
            max_squad_sessions: settings.max_squad_sessions,
            squad_sessions_open: i64::try_from(open + preparing).unwrap_or(i64::MAX),
            free_bytes: js_number(self.core.ports.free_memory_bytes()),
            min_free_bytes: settings.min_free_ram_gb * GIB,
            claude_runs_open: self.cli_runs_open(WorkItemAssigneeKind::Claude, "claude"),
            max_claude_runs: settings.max_claude_runs,
            agy_runs_open: self.cli_runs_open(WorkItemAssigneeKind::Agy, "agy"),
            max_agy_runs: settings.max_agy_runs,
            engine_worker: settings.engine_worker,
        }
    }

    /// Runs in flight: headless runs, and items an interactive pane of that CLI in herdr holds.
    fn cli_runs_open(&self, kind: WorkItemAssigneeKind, pane_kind: &str) -> i64 {
        let panes = self.core.ports.panes().panes;
        let open = self
            .items
            .iter()
            .filter(|item| occupies_agent(item.status))
            .filter(|item| {
                item.assignee.kind == kind
                    || (item.assignee.kind == WorkItemAssigneeKind::Herdr
                        && panes.iter().any(|pane| {
                            Some(pane.pane_id.as_str()) == item.assignee.pane_id.as_deref()
                                && pane.kind.as_deref() == Some(pane_kind)
                        }))
            })
            .count();
        i64::try_from(open).unwrap_or(i64::MAX)
    }

    /// Every herdr pane and omp session as a scheduler member, with its role note and whether it reads free.
    fn members(&self, view: &FolderView) -> Vec<SchedulerMember> {
        let notes: HashMap<String, &str> = self
            .roles
            .iter()
            .map(|role| (assignee_key(&role.agent), role.description.as_str()))
            .collect();
        let mut members = Vec::new();
        for pane in &view.roster.panes {
            let assignee = WorkItemAssignee {
                kind: WorkItemAssigneeKind::Herdr,
                pane_id: Some(pane.pane_id.clone()),
                session_id: None,
            };
            let key = assignee_key(&assignee);
            let observed = if view.roster.available {
                observe_herdr_status(pane.status)
            } else {
                AgentObservation::Unknown
            };
            members.push(SchedulerMember {
                note: notes.get(&key).map(|note| (*note).to_owned()),
                key,
                assignee,
                cwd: pane.cwd.clone(),
                role: None,
                free: observed == AgentObservation::Free,
                busy: matches!(observed, AgentObservation::Busy | AgentObservation::Blocked),
                squad_repo: None,
            });
        }
        for session in &view.sessions {
            let assignee = WorkItemAssignee {
                kind: WorkItemAssigneeKind::Session,
                pane_id: None,
                session_id: Some(session.id.clone()),
            };
            let key = assignee_key(&assignee);
            let squad = self.squad_session_ids.contains(&session.id);
            let observed = observe_assignee_session(&session.status, squad);
            members.push(SchedulerMember {
                note: notes.get(&key).map(|note| (*note).to_owned()),
                key,
                assignee,
                cwd: session.cwd.clone(),
                role: role_from_name(&session.role).filter(|role| *role != CompanyRole::Director),
                free: observed == AgentObservation::Free,
                busy: matches!(observed, AgentObservation::Busy | AgentObservation::Blocked),
                squad_repo: self
                    .squad_session_repos
                    .iter()
                    .find(|(id, _)| id == &session.id)
                    .map(|(_, repo)| repo.clone()),
            });
        }
        members
    }

    /// What the queue knows about the herdr pane or session an item names.
    pub(super) fn observe_assignee(
        &self,
        assignee: &WorkItemAssignee,
        view: &FolderView,
    ) -> AgentObservation {
        match assignee.kind {
            // CLI runs are reconciled from their run state, never observed as agents.
            WorkItemAssigneeKind::Claude | WorkItemAssigneeKind::Agy => AgentObservation::Unknown,
            WorkItemAssigneeKind::NewSession | WorkItemAssigneeKind::Auto => AgentObservation::Free,
            WorkItemAssigneeKind::Herdr => {
                if !view.roster.available {
                    return AgentObservation::Unknown;
                }
                view.roster
                    .panes
                    .iter()
                    .find(|pane| Some(pane.pane_id.as_str()) == assignee.pane_id.as_deref())
                    .map_or(AgentObservation::Gone, |pane| {
                        observe_herdr_status(pane.status)
                    })
            }
            WorkItemAssigneeKind::Session => view
                .sessions
                .iter()
                .find(|session| Some(session.id.as_str()) == assignee.session_id.as_deref())
                .map_or(AgentObservation::Gone, |session| {
                    observe_assignee_session(
                        &session.status,
                        self.squad_session_ids.contains(&session.id),
                    )
                }),
        }
    }

    /// Every item in queue order: priority first, then creation order.
    pub(super) fn queue_order(&self) -> Vec<ItemRef> {
        let mut items: Vec<&StoredWorkItem> = self.items.iter().collect();
        items.sort_by(|a, b| compare_queue((a.priority, a.sequence), (b.priority, b.sequence)));
        items
            .into_iter()
            .filter_map(|item| self.items.item_ref(&item.id))
            .collect()
    }

    /// Keys of the agents that have live items, in order of their oldest live item.
    pub(super) fn live_agent_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        for item in self.sorted_items() {
            // CLI items have no live pane/session to observe; their run state is reconciled directly.
            if !is_live(item) || !is_observed(item.assignee.kind) {
                continue;
            }
            let key = assignee_key(&item.assignee);
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }

    /// Live items of one agent, in queue order.
    pub(super) fn live_items_for(&self, key: &str) -> Vec<String> {
        self.queue_order()
            .into_iter()
            .filter(|r| {
                self.items
                    .get(&r.id)
                    .is_some_and(|item| is_live(item) && assignee_key(&item.assignee) == key)
            })
            .map(|r| r.id)
            .collect()
    }

    /// The #n of each listed item, kept on the waiting item so a removed dependency can still be named.
    pub(super) fn sequences_of(&self, ids: &[String]) -> Vec<(String, i64)> {
        ids.iter()
            .filter_map(|id| self.items.get(id).map(|dep| (id.clone(), dep.sequence)))
            .collect()
    }

    /// The prompt an item owes its agent: its text, the subagent line, the safe-work block, then acceptance.
    pub(super) fn prompt_for(
        &self,
        text: &str,
        acceptance: Option<&str>,
        agent: Option<&str>,
        assignee: &WorkItemAssignee,
    ) -> String {
        compose_dispatch_prompt(&DispatchPromptParts {
            text,
            acceptance,
            agent,
            read_only: self.is_read_only(agent),
            engine: Some(self.engine_of(assignee)),
        })
    }

    fn engine_of(&self, assignee: &WorkItemAssignee) -> PromptEngine {
        match assignee.kind {
            WorkItemAssigneeKind::Claude => PromptEngine::Claude,
            WorkItemAssigneeKind::Herdr => {
                let panes = self.core.ports.panes().panes;
                let kind = panes
                    .iter()
                    .find(|pane| Some(pane.pane_id.as_str()) == assignee.pane_id.as_deref())
                    .and_then(|pane| pane.kind.clone());
                match kind.as_deref() {
                    None | Some("omp" | "unknown") => PromptEngine::Omp,
                    Some("claude") => PromptEngine::Claude,
                    Some(_) => PromptEngine::Other,
                }
            }
            _ => PromptEngine::Omp,
        }
    }

    /// `applyRuntimeLimits`.
    pub(super) fn apply_runtime_limits(&self) {
        let live = (self.settings.max_squad_sessions + 4).max(4);
        let live = u64::try_from(live).unwrap_or(4);
        self.core
            .ports
            .set_live_runner_limits(live, (live + 6).max(10));
    }
}

/// A byte count as the JS number Node compares it as.
#[expect(
    clippy::cast_precision_loss,
    reason = "byte counts are JS numbers in Node"
)]
fn js_number(bytes: u64) -> f64 {
    bytes as f64
}
