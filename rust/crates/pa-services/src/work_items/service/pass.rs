//! The status pass: it moves each agent's items along from what herdr and the sessions report,
//! then starts every ready queued item the scheduler lets go.

use std::sync::Arc;

use pa_domain::company::work_items::js::{clip, js_trim, js_trim_end, parse_date};
use pa_domain::company::work_items::judge::JUDGE_NOT_MET_PREFIX;
use pa_domain::company::work_items::model::{
    AgentObservation, StoredWorkItem, WORK_ITEM_BLOCKER_DETAIL_MAX_CHARS, WORK_ITEM_GRACE_MS,
    WORK_ITEM_HERDR_START_MS, WORK_ITEM_RESULT_LINES, WORK_ITEM_RESULT_MAX_CHARS,
    WORK_ITEM_STALE_REPLY_MS, assignee_key, make_event, normalize_assignee, occupies_agent, reason,
};
use pa_domain::company::work_items::scheduler::{
    SchedulerDecision, SchedulerMember, checkout_name, decide_start, role_name,
    squad_workstream_key,
};
use pa_domain::company::work_items::settings::GIB;
use pa_domain::company::work_items::text::without_terminal_escapes;
use pa_protocol::messages::{
    CompanyRole, WorkItemAssignee, WorkItemAssigneeKind, WorkItemBlocker, WorkItemBlockerKind,
    WorkItemEventKind, WorkItemStatus,
};

use super::errors::{Refusal, Res, describe, msg, plain};
use super::items::ItemRef;
use super::rules::push_event;
use super::state::State;
use super::{AgentStart, PortError, WorkItemService};

/// A blocker with the detail a hold shows.
pub(super) fn blocker(
    kind: WorkItemBlockerKind,
    area: Option<String>,
    detail: Option<String>,
) -> WorkItemBlocker {
    WorkItemBlocker {
        kind,
        sequence: None,
        area,
        running: None,
        limit: None,
        detail,
    }
}

/// The last non-empty screen lines, as a result, without terminal colour codes.
fn summarize_screen(text: &str) -> Option<String> {
    let cleaned = without_terminal_escapes(text);
    let lines: Vec<&str> = cleaned
        .split('\n')
        .map(js_trim_end)
        .filter(|line| !js_trim(line).is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let from = lines.len().saturating_sub(WORK_ITEM_RESULT_LINES);
    Some(clip(&lines[from..].join("\n"), WORK_ITEM_RESULT_MAX_CHARS))
}

/// The drive a path sits on, as `diskDriveLabel` names it (`path.parse(repo).root` without its trailing slashes).
fn disk_drive_label(repo: &str) -> String {
    let bytes = repo.as_bytes();
    let separator = |at: usize| matches!(bytes.get(at), Some(b'/' | b'\\'));
    let root_len = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2 + usize::from(separator(2))
    } else if separator(0) && separator(1) {
        // A UNC path: the server and the share are the root.
        let mut parts = 0;
        let mut end = repo.len();
        for (at, ch) in repo.char_indices().skip(2) {
            if ch == '/' || ch == '\\' {
                parts += 1;
                if parts == 2 {
                    end = at + 1;
                    break;
                }
            }
        }
        end
    } else {
        usize::from(separator(0))
    };
    let root = &repo[..root_len];
    let trimmed = root.trim_end_matches(['/', '\\']);
    if !trimmed.is_empty() {
        trimmed.to_owned()
    } else if !root.is_empty() {
        root.to_owned()
    } else {
        repo.to_owned()
    }
}

/// `Intl.NumberFormat('vi-VN', {maximumFractionDigits: 1})`: a comma for decimals, a dot for thousands.
fn format_gb(value: f64) -> String {
    let tenths = (value * 10.0).round();
    let whole = (tenths / 10.0).trunc();
    let frac = (tenths - whole * 10.0).abs();
    let digits = format!("{whole:.0}");
    let mut grouped = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 && ch != '-' {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    if frac > 0.0 {
        format!("{grouped},{frac:.0}")
    } else {
        grouped
    }
}

/// What the sync part of `advance` leaves to do once a port answered.
enum Next {
    Done,
    /// A compact squad item is blocked on a question: read the screen, then fail it.
    ReadBlocked {
        assignee: WorkItemAssignee,
        reason: &'static str,
    },
    /// An idle agent: check its reply, then finish the item.
    Settle {
        assignee: WorkItemAssignee,
        elapsed: i64,
        before: Option<String>,
    },
}

impl State {
    /// One agent's turn in a pass: gone agents fail their items; otherwise the active item advances.
    fn pass_step(
        &mut self,
        key: &str,
        view: &super::state::FolderView,
    ) -> Option<(String, AgentObservation)> {
        let ids = self.live_items_for(key);
        let first = self.items.get(ids.first()?)?;
        let observation = self.observe_assignee(&first.assignee, view);
        match observation {
            AgentObservation::Unknown => None,
            AgentObservation::Gone => {
                let why = if first.assignee.kind == WorkItemAssigneeKind::Herdr {
                    reason::HERDR_GONE
                } else {
                    reason::SESSION_GONE
                };
                for id in &ids {
                    self.fail(id, why, None);
                }
                None
            }
            _ => {
                let active = ids
                    .iter()
                    .find(|id| self.items.get(id).is_some_and(|i| occupies_agent(i.status)))?;
                Some((active.clone(), observation))
            }
        }
    }

    fn advance_step(&mut self, id: &str, observation: AgentObservation) -> Next {
        let Some(item) = self.items.get(id) else {
            return Next::Done;
        };
        let (status, assignee) = (item.status, item.assignee.clone());
        match observation {
            AgentObservation::Busy => {
                if status == WorkItemStatus::NeedsInput {
                    self.set_status(id, WorkItemStatus::Running, None, "Agent làm tiếp.");
                }
                self.observed_busy.insert(id.to_owned());
                Next::Done
            }
            AgentObservation::Blocked => self.blocked_step(id, status, assignee),
            AgentObservation::Free => self.free_step(id, assignee),
            _ => Next::Done,
        }
    }

    fn blocked_step(
        &mut self,
        id: &str,
        status: WorkItemStatus,
        assignee: WorkItemAssignee,
    ) -> Next {
        if status != WorkItemStatus::Running {
            return Next::Done;
        }
        let why = if assignee.kind == WorkItemAssigneeKind::Herdr {
            reason::NEEDS_INPUT_HERDR
        } else {
            reason::NEEDS_INPUT_SESSION
        };
        if self.is_compact(id) {
            return Next::ReadBlocked {
                assignee,
                reason: why,
            };
        }
        self.set_status(id, WorkItemStatus::NeedsInput, Some(why), why);
        Next::Done
    }

    fn is_compact(&self, id: &str) -> bool {
        self.items
            .get(id)
            .and_then(|item| item.squad_run_id.as_deref())
            .is_some_and(|run| self.core.ports.is_compact_squad_proposal(run))
    }

    fn free_step(&mut self, id: &str, assignee: WorkItemAssignee) -> Next {
        let Some(item) = self.items.get(id) else {
            return Next::Done;
        };
        // A judge that held the item for the user keeps it in needs-input until the user acts.
        let held = item.status == WorkItemStatus::NeedsInput
            && item
                .reason
                .as_deref()
                .is_some_and(|why| why.starts_with(JUDGE_NOT_MET_PREFIX));
        if held || self.sending.contains(id) {
            return Next::Done;
        }
        let dispatched = item
            .dispatched_at
            .as_deref()
            .map_or(0, |at| parse_date(at).unwrap_or(0));
        let elapsed = self.now() - dispatched;
        // An agent herdr just opened takes a while to read a long brief before herdr shows it busy: an
        // idle pane is not taken for a finished one until it was seen at work, or the start window ends.
        let window = if assignee.kind == WorkItemAssigneeKind::Herdr {
            WORK_ITEM_HERDR_START_MS
        } else {
            WORK_ITEM_GRACE_MS
        };
        let window = i64::try_from(window).unwrap_or(i64::MAX);
        let grace = i64::try_from(WORK_ITEM_GRACE_MS).unwrap_or(i64::MAX);
        if !self.observed_busy.contains(id) && elapsed < window {
            if elapsed >= grace {
                self.schedule_grace_check();
            }
            return Next::Done;
        }
        Next::Settle {
            assignee,
            elapsed,
            before: self.reply_at_send.get(id).cloned(),
        }
    }

    fn live_queued(&self, item: &ItemRef) -> Option<&StoredWorkItem> {
        self.items.get(&item.id).filter(|current| {
            self.items.is_current(item) && current.status == WorkItemStatus::Queued
        })
    }
}

impl WorkItemService {
    /// One status pass. It judges every agent that has live items (finished, gone, or still busy),
    /// then starts each ready queued item the scheduler lets go, in queue order.
    pub(super) async fn pass(self: &Arc<Self>) {
        let (view, keys) = {
            let st = self.st();
            (st.view(), st.live_agent_keys())
        };
        for key in keys {
            let next = self.st().pass_step(&key, &view);
            if let Some((id, observation)) = next {
                self.advance(&id, observation).await;
            }
        }
        {
            let mut st = self.st();
            st.reconcile_claude_runs();
            st.reconcile_agy_runs();
        }
        self.start_queued().await;
    }

    /// Moves a running or waiting item along, given what its agent is doing now.
    async fn advance(self: &Arc<Self>, id: &str, observation: AgentObservation) {
        let next = self.st().advance_step(id, observation);
        match next {
            Next::Done => {}
            Next::ReadBlocked { assignee, reason } => {
                let screen = self.read_holder_result(&assignee).await;
                let mut st = self.st();
                if st
                    .items
                    .get(id)
                    .is_none_or(|item| item.status != WorkItemStatus::Running)
                {
                    return;
                }
                let result = clip(
                    &format!(
                        "Agent dừng chờ trả lời: {}",
                        screen.as_deref().unwrap_or(reason)
                    ),
                    WORK_ITEM_RESULT_MAX_CHARS,
                );
                if let Some(item) = st.items.get_mut(id) {
                    item.result = Some(result.clone());
                }
                st.fail(id, &result, Some(&result));
            }
            Next::Settle {
                assignee,
                elapsed,
                before,
            } => {
                if self
                    .reply_unchanged(&assignee, elapsed, before.as_deref())
                    .await
                {
                    // An idle pane sends no event when its transcript grows: look again after a while.
                    self.st().schedule_grace_check();
                    return;
                }
                self.st().reply_at_send.remove(id);
                self.complete(id, assignee).await;
            }
        }
    }

    /// True while a herdr agent's last reply is still the one it had when the item was sent.
    async fn reply_unchanged(
        &self,
        assignee: &WorkItemAssignee,
        elapsed: i64,
        before: Option<&str>,
    ) -> bool {
        let Some(before) = before else { return false };
        if assignee.kind != WorkItemAssigneeKind::Herdr {
            return false;
        }
        // An agent that never writes a new reply (its transcript moved) still finishes in the end.
        if elapsed >= i64::try_from(WORK_ITEM_STALE_REPLY_MS).unwrap_or(i64::MAX) {
            return false;
        }
        let now = self
            .core
            .ports
            .pane_last_reply(assignee.pane_id.as_deref().unwrap_or(""))
            .await;
        now.as_deref().is_none_or(|reply| reply == before)
    }

    /// The agent stopped after working. The item goes to review, with its last reply as the result.
    async fn complete(self: &Arc<Self>, id: &str, assignee: WorkItemAssignee) {
        let before = self.st().items.get(id).map(|item| item.status);
        let result = self.read_holder_result(&assignee).await;
        let mut st = self.st();
        // The user may have acted while the screen was read; only a still-running item moves.
        let moves = st
            .items
            .get(id)
            .is_some_and(|item| Some(item.status) == before && occupies_agent(item.status));
        if moves {
            st.move_to_review(id, result, "Agent đã dừng.");
        }
    }

    /// The holder's last reply: a herdr pane's transcript or screen, or a board session's transcript.
    async fn read_holder_result(&self, assignee: &WorkItemAssignee) -> Option<String> {
        match (assignee.kind, &assignee.pane_id, &assignee.session_id) {
            (WorkItemAssigneeKind::Herdr, Some(pane), _) => self.read_result(pane).await,
            (WorkItemAssigneeKind::Session, _, Some(session)) => {
                let reply = self.core.ports.session_last_reply(session).await?;
                let reply = js_trim(&reply);
                (!reply.is_empty()).then(|| clip(reply, WORK_ITEM_RESULT_MAX_CHARS))
            }
            _ => None,
        }
    }

    /// The agent's last reply from its transcript when it can be read, else the screen's last lines.
    pub(super) async fn read_result(&self, pane_id: &str) -> Option<String> {
        if let Some(reply) = self.core.ports.pane_last_reply(pane_id).await {
            let reply = js_trim(&reply);
            if !reply.is_empty() {
                return Some(clip(reply, WORK_ITEM_RESULT_MAX_CHARS));
            }
        }
        match self.core.ports.screen_text(pane_id).await {
            Ok(text) => summarize_screen(&text),
            Err(_) => None,
        }
    }

    /// Makes sequential scheduling decisions, then waits for all selected worktree starts together.
    async fn start_queued(self: &Arc<Self>) {
        let mut parallel = Vec::new();
        let candidates = self.st().queue_order();
        for candidate in candidates {
            let Some((decision, creates)) = self.st().select_start(&candidate) else {
                continue;
            };
            let service = Arc::clone(self);
            let starting = async move {
                service.run_start(&candidate, decision, creates).await;
                service.st().in_flight.retain(|(id, _)| id != &candidate.id);
            };
            if creates {
                parallel.push(self.core.track.spawn(starting));
            } else {
                starting.await;
            }
        }
        for task in parallel {
            let _ = task.await;
        }
    }

    async fn run_start(
        self: &Arc<Self>,
        item: &ItemRef,
        decision: SchedulerDecision,
        creates: bool,
    ) {
        if creates {
            let repo = self.st().repo_of(&item.id);
            if let Some(blocker) = self.worktree_disk_blocker(&repo).await {
                let mut st = self.st();
                if st.live_queued(item).is_some() {
                    st.hold(&item.id, blocker);
                }
                return;
            }
        }
        self.start_item(item, decision).await;
    }

    async fn worktree_disk_blocker(&self, repo: &str) -> Option<WorkItemBlocker> {
        let drive = disk_drive_label(repo);
        let free = match self.core.ports.free_disk_bytes(repo).await {
            Ok(free) => free,
            Err(error) => {
                let detail = format!(
                    "Không đọc được dung lượng trống của ổ {drive}: {}. Chờ kiểm tra lại trước khi tạo worktree.",
                    describe(&error)
                );
                let detail = clip(&detail, WORK_ITEM_BLOCKER_DETAIL_MAX_CHARS);
                return Some(blocker(
                    WorkItemBlockerKind::DiskFull,
                    Some(drive),
                    Some(detail),
                ));
            }
        };
        let required = self.st().settings.min_free_disk_gb.unwrap_or(10.0);
        #[expect(
            clippy::cast_precision_loss,
            reason = "byte counts are JS numbers in Node"
        )]
        let free = free as f64;
        if free >= required * GIB {
            return None;
        }
        let detail = format!(
            "Ổ {drive} còn {} GB, cần {} GB để tạo worktree.",
            format_gb(free / GIB),
            format_gb(required)
        );
        Some(blocker(
            WorkItemBlockerKind::DiskFull,
            Some(drive),
            Some(detail),
        ))
    }
}

impl State {
    pub(super) fn repo_of(&self, id: &str) -> String {
        self.items
            .get(id)
            .and_then(|item| item.repo.clone())
            .unwrap_or_else(|| self.workspace().to_owned())
    }

    /// Picks what to do with one queued candidate: its decision and whether it makes a worktree.
    /// Earlier starts may save, fail or cancel items, so each candidate gets a fresh context.
    fn select_start(&mut self, candidate: &ItemRef) -> Option<(SchedulerDecision, bool)> {
        let item = self.live_queued(candidate)?;
        if self.in_flight_contains(&candidate.id) || !self.is_ready(item) {
            return None;
        }
        let decision = decide_start(
            &self.scheduler_item(item),
            &self.scheduler_context(&self.view()),
        );
        if matches!(decision, SchedulerDecision::Wait { .. }) {
            if self.held.remove(&candidate.id).is_some() {
                self.publish_state();
            }
            return None;
        }
        let creates = needs_new_worktree(item, &decision);
        self.held.remove(&candidate.id);
        self.in_flight
            .push((candidate.id.clone(), decision.clone()));
        Some((decision, creates))
    }
}

fn needs_new_worktree(item: &StoredWorkItem, decision: &SchedulerDecision) -> bool {
    if item.worktree.is_some() || item.in_place {
        return false;
    }
    match decision {
        SchedulerDecision::Open { isolate, .. } => *isolate,
        SchedulerDecision::Claude { read_only, .. } | SchedulerDecision::Agy { read_only, .. } => {
            !read_only
        }
        _ => false,
    }
}

/// How the board names a scheduler member in a history line.
fn member_label(member: &SchedulerMember) -> String {
    if member.assignee.kind == WorkItemAssigneeKind::Herdr {
        return format!(
            "pane herdr {}",
            member.assignee.pane_id.as_deref().unwrap_or("")
        );
    }
    match &member.cwd {
        None => "phiên omp".to_owned(),
        Some(cwd) => format!("phiên omp trong {}", checkout_name(cwd)),
    }
}

impl WorkItemService {
    /// Starts one item the scheduler let go. An auto item takes the member chosen for it; a decision
    /// to open a session opens it first, and the session is remembered as the squad's.
    async fn start_item(self: &Arc<Self>, item: &ItemRef, decision: SchedulerDecision) {
        let Some(auto) = self
            .st()
            .live_queued(item)
            .map(|i| i.assignee.kind == WorkItemAssigneeKind::Auto)
        else {
            return;
        };
        let started = match decision {
            SchedulerDecision::Claude { cwd, read_only } => {
                self.start_cli(item, WorkItemAssigneeKind::Claude, cwd, read_only, auto)
                    .await
            }
            SchedulerDecision::Agy { cwd, read_only } => {
                self.start_cli(item, WorkItemAssigneeKind::Agy, cwd, read_only, auto)
                    .await
            }
            SchedulerDecision::Open { cwd, role, isolate } => {
                self.start_open(item, &cwd, role, isolate, auto).await
            }
            SchedulerDecision::Use { member } => {
                if auto {
                    let mut st = self.st();
                    let at = st.iso();
                    if let Some(entry) = st.items.get_mut(&item.id) {
                        entry.assignee = normalize_assignee(&member.assignee);
                        let note = format!("Tự chọn: {}.", member_label(&member));
                        push_event(
                            entry,
                            make_event(&at, WorkItemEventKind::Assigned, Some(&note)),
                        );
                    }
                }
                true
            }
            SchedulerDecision::Wait { .. } => false,
        };
        if !started {
            return;
        }
        self.st().held.remove(&item.id);
        self.dispatch(item).await;
    }

    /// A Claude Code or agy item: in its repo or worktree, as a herdr tab when herdr can open one.
    async fn start_cli(
        self: &Arc<Self>,
        item: &ItemRef,
        kind: WorkItemAssigneeKind,
        cwd: String,
        read_only: bool,
        auto: bool,
    ) -> bool {
        let in_place = self
            .st()
            .items
            .get(&item.id)
            .is_some_and(|entry| entry.in_place);
        // In-place items keep the chosen checkout; other editing runs receive an isolated worktree.
        let cwd = if read_only || in_place {
            cwd
        } else {
            match self.isolated_checkout(item, &cwd).await {
                Some(cwd) => cwd,
                None => return false,
            }
        };
        if auto {
            let mut st = self.st();
            if st.live_queued(item).is_none() {
                return false;
            }
            let prompt = st.items.get(&item.id).map(|entry| {
                let chosen = WorkItemAssignee {
                    kind,
                    pane_id: None,
                    session_id: None,
                };
                st.prompt_for(
                    &entry.text,
                    entry.acceptance.as_deref(),
                    entry.agent.as_deref(),
                    &chosen,
                )
            });
            if let (Some(prompt), Some(entry)) = (prompt, st.items.get_mut(&item.id)) {
                entry.pending_prompt = prompt;
            }
        }
        let name = if kind == WorkItemAssigneeKind::Agy {
            "agy"
        } else {
            "claude"
        };
        let Ok(pane) = self.open_agent_pane(item, name, &cwd, read_only).await else {
            return false;
        };
        let mut st = self.st();
        if st.live_queued(item).is_none() {
            return false;
        }
        let at = st.iso();
        let Some(entry) = st.items.get_mut(&item.id) else {
            return false;
        };
        // With herdr linked the CLI runs as an interactive agent in its own tab; otherwise headless.
        if let Some(pane) = pane {
            entry.assignee = WorkItemAssignee {
                kind: WorkItemAssigneeKind::Herdr,
                pane_id: Some(pane.clone()),
                session_id: None,
            };
            let cli = if kind == WorkItemAssigneeKind::Agy {
                "Antigravity (agy)"
            } else {
                "Claude Code"
            };
            push_event(
                entry,
                make_event(
                    &at,
                    WorkItemEventKind::Assigned,
                    Some(&format!("Mở {cli} trong tab herdr {pane}.")),
                ),
            );
        } else if auto {
            entry.assignee = WorkItemAssignee {
                kind,
                pane_id: None,
                session_id: None,
            };
            let cli = if kind == WorkItemAssigneeKind::Agy {
                "Antigravity (agy)"
            } else {
                "Claude Code (claude -p)"
            };
            push_event(
                entry,
                make_event(
                    &at,
                    WorkItemEventKind::Assigned,
                    Some(&format!("Tự chọn: {cli}.")),
                ),
            );
        }
        true
    }

    /// An omp item: an agent in its own herdr tab, else a board chat session.
    async fn start_open(
        self: &Arc<Self>,
        item: &ItemRef,
        repo_cwd: &str,
        role: CompanyRole,
        isolate: bool,
        auto: bool,
    ) -> bool {
        let (compact, chat_item) = {
            let st = self.st();
            let Some(entry) = st.items.get(&item.id) else {
                return false;
            };
            let run = entry.squad_run_id.as_deref();
            let compact = entry.assignee.kind == WorkItemAssigneeKind::NewSession
                && run.is_some_and(|run| st.core.ports.is_compact_squad_proposal(run));
            (compact, compact || run.is_none())
        };
        let cwd = if isolate {
            match self.isolated_checkout(item, repo_cwd).await {
                Some(cwd) => cwd,
                None => return false,
            }
        } else {
            repo_cwd.to_owned()
        };
        let Ok(pane) = self.open_agent_pane(item, "omp", &cwd, false).await else {
            return false;
        };
        if let Some(pane) = pane {
            let mut st = self.st();
            let at = st.iso();
            let Some(entry) = st.items.get_mut(&item.id) else {
                return false;
            };
            entry.assignee = WorkItemAssignee {
                kind: WorkItemAssigneeKind::Herdr,
                pane_id: Some(pane.clone()),
                session_id: None,
            };
            let note = format!("Mở omp trong tab herdr {pane} ({}).", checkout_name(&cwd));
            push_event(
                entry,
                make_event(&at, WorkItemEventKind::Assigned, Some(&note)),
            );
            return true;
        }
        let opened = self
            .core
            .ports
            .open_chat(
                &cwd,
                if chat_item { CompanyRole::Chat } else { role },
                &squad_workstream_key(role, &cwd),
            )
            .await;
        let mut st = self.st();
        match opened {
            // Node may have opened it: the item stays queued for the next start, not failed.
            Err(error) if error.is_outcome_unknown() => false,
            Err(error) => {
                // A full omp runner pool is temporary: the item waits and the next pass tries it again.
                if error.code.as_deref() == Some("company_pool_full") {
                    st.hold(&item.id, blocker(WorkItemBlockerKind::PoolFull, None, None));
                } else {
                    st.fail(&item.id, reason::OPEN_FAILED, Some(&describe(&error)));
                }
                false
            }
            Ok(session_id) => {
                st.record_squad_session(&session_id, repo_cwd);
                let at = st.iso();
                let Some(entry) = st.items.get_mut(&item.id) else {
                    return false;
                };
                entry.assignee = WorkItemAssignee {
                    kind: WorkItemAssigneeKind::Session,
                    pane_id: None,
                    session_id: Some(session_id),
                };
                let note = if compact {
                    format!(
                        "Phiên omp vai {} trong {} (dùng lại phiên rảnh hoặc đang đậu nếu có).",
                        role_name(role),
                        checkout_name(&cwd)
                    )
                } else if auto {
                    format!(
                        "Tự chọn: mở phiên omp mới trong {}.",
                        checkout_name(repo_cwd)
                    )
                } else {
                    "Mở phiên omp mới cho việc này.".to_owned()
                };
                push_event(
                    entry,
                    make_event(&at, WorkItemEventKind::Assigned, Some(&note)),
                );
                true
            }
        }
    }

    /// Opens the item's agent (omp, Claude Code or agy) in its own herdr tab: the pane id, `None` when
    /// herdr cannot open one (the board then runs it), or `Err` when the open failed and failed the item.
    async fn open_agent_pane(
        &self,
        item: &ItemRef,
        kind: &str,
        cwd: &str,
        read_only: bool,
    ) -> Result<Option<String>, ()> {
        let args = {
            let st = self.st();
            if !st.ports().panes().available {
                return Ok(None);
            }
            // An unattended omp in a large TypeScript worktree starts its own tsserver; board runs go without LSP.
            match kind {
                "claude" => {
                    let permission = if read_only {
                        "plan".to_owned()
                    } else {
                        serde_json::to_value(st.settings.claude_permission)
                            .ok()
                            .and_then(|value| value.as_str().map(str::to_owned))
                            .unwrap_or_else(|| "auto".to_owned())
                    };
                    vec!["--permission-mode".to_owned(), permission]
                }
                "omp" => vec!["--no-lsp".to_owned()],
                _ => Vec::new(),
            }
        };
        let name: String = item.id.chars().take(8).collect();
        let start = AgentStart {
            cwd: cwd.to_owned(),
            kind: kind.to_owned(),
            name: format!("{kind}-{name}"),
            args,
        };
        let Some(opening) = self.core.ports.start_agent(start) else {
            return Ok(None);
        };
        match opening.await {
            Ok(pane) => Ok(Some(pane)),
            Err(error) => {
                let mut st = self.st();
                if st.items.is_current(item) {
                    st.fail(&item.id, reason::AGENT_PANE_FAILED, Some(&describe(&error)));
                }
                Err(())
            }
        }
    }

    /// The checkout an editing item's new session opens in: the worktree made for the item earlier,
    /// or a new one in its repo. `None` when that failed; the item then waits with a worktree blocker.
    async fn isolated_checkout(self: &Arc<Self>, item: &ItemRef, repo: &str) -> Option<String> {
        let short: String = {
            let mut st = self.st();
            let at = st.iso();
            let entry = st.items.get_mut(&item.id)?;
            if let Some(worktree) = &entry.worktree {
                return Some(worktree.path.clone());
            }
            // Making a worktree of a large repo takes a while (fetch, checkout, setup script): say so.
            // A retry after a failed attempt says nothing new: the note stays the item's last event.
            let last = entry
                .history
                .last()
                .and_then(|event| event.message.as_deref());
            if last != Some(msg::WORKTREE_MAKING) {
                push_event(
                    entry,
                    make_event(&at, WorkItemEventKind::Note, Some(msg::WORKTREE_MAKING)),
                );
            }
            let short = item.id.chars().take(8).collect();
            st.commit();
            short
        };
        let worktree = match self.core.ports.create_worktree(repo, &short).await {
            Ok(worktree) => worktree,
            Err(error) => return self.worktree_create_failed(item, repo, &error),
        };
        let folder = self.core.workspace.clone();
        if let Some(prepare) = self
            .core
            .ports
            .prepare_worktree(&folder, repo, &worktree.path)
            && let Err(error) = prepare.await
        {
            // Node may have run the script: nothing is decided for the item now.
            if error.is_outcome_unknown() {
                return None;
            }
            let mut st = self.st();
            if let Some(entry) = st.items.get_mut(&item.id) {
                entry.worktree = Some(worktree);
            }
            st.fail(
                &item.id,
                &format!("Script chuẩn bị worktree thất bại: {}", error.message),
                None,
            );
            return None;
        }
        {
            let mut st = self.st();
            if let Some(entry) = st.items.get_mut(&item.id) {
                entry.worktree = Some(worktree.clone());
            }
            st.commit();
            // The user marked or cancelled the item while its worktree was made: it is kept on the
            // item, so "Dọn worktree" still reaches it, and nothing starts.
            st.live_queued(item)?;
        }
        // The worktree must be on disk before its session opens; otherwise a restart would make another.
        if !self.writes_landed().await {
            let detail = "không lưu được việc để nhớ worktree".to_owned();
            self.st().hold_if_current(
                item,
                blocker(WorkItemBlockerKind::Worktree, None, Some(detail)),
            );
            return None;
        }
        Some(worktree.path)
    }

    fn worktree_create_failed(
        &self,
        item: &ItemRef,
        repo: &str,
        error: &PortError,
    ) -> Option<String> {
        let detail = clip(&describe(error), WORK_ITEM_BLOCKER_DETAIL_MAX_CHARS);
        let mut st = self.st();
        // A folder that is not a git repo has nothing to isolate: the item runs in the folder itself,
        // instead of waiting for a worktree that can never be made.
        if detail.to_lowercase().contains("not a git repository") {
            let at = st.iso();
            if let Some(entry) = st.items.get_mut(&item.id) {
                let note =
                    "Thư mục này không phải repo git: chạy ngay trong thư mục, không tạo worktree.";
                push_event(entry, make_event(&at, WorkItemEventKind::Note, Some(note)));
            }
            return Some(repo.to_owned());
        }
        st.hold_if_current(
            item,
            blocker(WorkItemBlockerKind::Worktree, None, Some(detail)),
        );
        None
    }

    /// Sends a queued item to its agent. `start_item` has already chosen the agent and opened its session.
    async fn dispatch(self: &Arc<Self>, item: &ItemRef) {
        let id = item.id.clone();
        let (at, before) = {
            let mut st = self.st();
            if !st.items.is_current(item) {
                return;
            }
            let at = st.iso();
            let Some(entry) = st.items.get_mut(&id) else {
                return;
            };
            let before = (
                entry.dispatched_at.clone(),
                entry.updated_at.clone(),
                entry.reason.clone(),
            );
            entry.status = WorkItemStatus::Running;
            entry.dispatched_at = Some(at.clone());
            entry.updated_at.clone_from(&at);
            entry.reason = None;
            entry.result = None;
            push_event(entry, make_event(&at, WorkItemEventKind::Dispatched, None));
            st.commit();
            (at, before)
        };
        // The running state must be on disk before the agent gets the prompt: otherwise a restart
        // would find the item still queued and send it a second time.
        if !self.writes_landed().await {
            let mut st = self.st();
            let still = st.items.get(&id).is_some_and(|entry| {
                entry.status == WorkItemStatus::Running
                    && entry.dispatched_at.as_deref() == Some(&at)
            });
            if still {
                if let Some(entry) = st.items.get_mut(&id) {
                    entry.status = WorkItemStatus::Queued;
                    entry.dispatched_at = before.0;
                    entry.updated_at = before.1;
                    entry.reason = Some(reason::SAVE_FAILED.to_owned());
                }
                st.commit();
            }
            return;
        }
        self.send_and_settle(&id, &at).await;
    }

    async fn send_and_settle(self: &Arc<Self>, id: &str, at: &str) {
        // Guarded before the first await: a pass while the baseline reply is read must not finish it.
        let pane = {
            let mut st = self.st();
            st.sending.insert(id.to_owned());
            st.items
                .get(id)
                .filter(|entry| entry.assignee.kind == WorkItemAssigneeKind::Herdr)
                .and_then(|entry| entry.assignee.pane_id.clone())
        };
        if let Some(pane) = pane
            && let Some(previous) = self.core.ports.pane_last_reply(&pane).await
        {
            self.st().reply_at_send.insert(id.to_owned(), previous);
        }
        let sent = self.send(id).await;
        let mut st = self.st();
        st.sending.remove(id);
        let current = st.items.get(id).is_some_and(|entry| {
            entry.status == WorkItemStatus::Running && entry.dispatched_at.as_deref() == Some(at)
        });
        if let Err(error) = sent {
            st.reply_at_send.remove(id);
            // The agent may have the prompt: the item stays running for the next start's grace check.
            if current && !error.is_outcome_unknown() {
                st.fail(
                    id,
                    &reason::send_failed(&error.message),
                    Some(&clip(&error.message, 200)),
                );
            }
            return;
        }
        // The grace window runs from when the agent took the prompt, not from when sending began.
        let now = st.iso();
        if let Some(entry) = st.items.get_mut(id) {
            if current {
                entry.dispatched_at = Some(now);
            }
            entry.pending_prompt = String::new();
        }
        st.commit();
        st.schedule_grace_check();
    }

    async fn send(self: &Arc<Self>, id: &str) -> Res<()> {
        enum Plan {
            Run,
            Prompt(String, String),
            Session {
                id: String,
                text: String,
                parked: bool,
                mode: &'static str,
            },
        }
        let plan = {
            let mut st = self.st();
            let Some(entry) = st.items.get(id) else {
                return Err(plain("item has no agent to send to yet"));
            };
            let (text, assignee) = (entry.pending_prompt.clone(), entry.assignee.clone());
            match assignee.kind {
                WorkItemAssigneeKind::Claude => {
                    st.start_claude_run(id, &text).map(|()| Plan::Run)?
                }
                WorkItemAssigneeKind::Agy => st.start_agy_run(id, &text).map(|()| Plan::Run)?,
                WorkItemAssigneeKind::Herdr => {
                    Plan::Prompt(assignee.pane_id.unwrap_or_default(), text)
                }
                WorkItemAssigneeKind::Session => {
                    let session_id = assignee.session_id.unwrap_or_default();
                    let sessions = st.ports().sessions();
                    let view = sessions.iter().find(|entry| entry.id == session_id);
                    Plan::Session {
                        parked: view.is_some_and(|view| view.status == "parked"),
                        mode: if view.is_some_and(|view| view.role == "chat") {
                            "chat"
                        } else {
                            "company"
                        },
                        id: session_id,
                        text,
                    }
                }
                _ => return Err(plain("item has no agent to send to yet")),
            }
        };
        let ports = &self.core.ports;
        match plan {
            Plan::Run => Ok(()),
            Plan::Prompt(pane, text) => ports.prompt(&pane, &text).await.map_err(Refusal::from),
            Plan::Session {
                id,
                text,
                parked,
                mode,
            } => {
                // A parked session is brought back first: a prompt sent to it would be refused.
                if parked {
                    ports.wake(&id).await.map_err(Refusal::from)?;
                }
                ports
                    .submit(&id, &text, mode, &ports.new_id())
                    .await
                    .map_err(Refusal::from)
            }
        }
    }

    /// Waits for pending writes; true when the newest one reached the disk.
    pub(super) async fn writes_landed(&self) -> bool {
        self.core.writer.settle().await;
        !self.core.writer.last_failed()
    }
}

impl State {
    fn hold_if_current(&mut self, item: &ItemRef, blocker: WorkItemBlocker) {
        if self.items.is_current(item) {
            self.hold(&item.id, blocker);
        }
    }

    /// The keys an item may be found under in a pass: kept for the maintenance tick's park check.
    pub(super) fn session_busy(&self, session_id: &str) -> bool {
        self.items.iter().any(|item| {
            item.assignee.kind == WorkItemAssigneeKind::Session
                && item.assignee.session_id.as_deref() == Some(session_id)
                && matches!(
                    item.status,
                    WorkItemStatus::Queued | WorkItemStatus::Running | WorkItemStatus::NeedsInput
                )
        })
    }
}

#[allow(dead_code)]
fn _keep(_: &str) -> String {
    assignee_key(&WorkItemAssignee {
        kind: WorkItemAssigneeKind::Auto,
        pane_id: None,
        session_id: None,
    })
}
