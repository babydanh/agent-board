//! Claude Code and Antigravity runs: starting them for an item, following their views, and settling
//! an item when its run ends.

use pa_domain::company::work_items::dispatch_prompt::DEFAULT_AGENT;
use pa_domain::company::work_items::js::clip;
use pa_domain::company::work_items::model::{WORK_ITEM_RESULT_MAX_CHARS, reason};
use pa_protocol::messages::{
    WorkItemAgyRun, WorkItemAgyRunMode, WorkItemAssigneeKind, WorkItemClaudeRun,
    WorkItemClaudeRunMode, WorkItemStatus,
};
use serde_json::{Value, json};

use super::errors::{Res, plain};
use super::state::State;
use super::{RunKind, WorkItemService};

fn text(view: &Value, key: &str) -> Option<String> {
    view[key].as_str().map(str::to_owned)
}

fn number(view: &Value, key: &str) -> Option<i64> {
    view[key].as_i64()
}

impl State {
    /// The Claude Code subagent an item runs as: its role name, when Claude Code has an agent by that name.
    fn claude_agent_for(&self, agent: Option<&str>) -> Option<String> {
        let agent = agent.filter(|name| *name != DEFAULT_AGENT)?;
        self.catalog
            .claude_agents
            .iter()
            .any(|name| name == agent)
            .then(|| agent.to_owned())
    }

    /// The checkout a CLI run starts in: the repo for a read-only or in-place item, else its worktree.
    fn run_cwd(&self, id: &str, read_only: bool, missing: &str) -> Res<String> {
        let item = self.items.get(id).ok_or_else(|| plain(missing))?;
        if read_only || item.in_place {
            return Ok(item
                .repo
                .clone()
                .unwrap_or_else(|| self.workspace().to_owned()));
        }
        item.worktree
            .as_ref()
            .map(|worktree| worktree.path.clone())
            .ok_or_else(|| plain(missing))
    }

    /// Starts the Claude Code run that carries a dispatched item. A follow-up resumes the session
    /// the run opened.
    pub(super) fn start_claude_run(&mut self, id: &str, prompt: &str) -> Res<()> {
        let item = self.items.get(id).ok_or_else(|| plain("item is gone"))?;
        let read_only = self.is_read_only(item.agent.as_deref());
        let cwd = self.run_cwd(
            id,
            read_only,
            "Việc này chưa có worktree để Claude Code làm.",
        )?;
        let item = self.items.get(id).ok_or_else(|| plain("item is gone"))?;
        let session_id = item
            .claude_run
            .as_ref()
            .and_then(|run| run.session_id.clone());
        let repo = item
            .repo
            .clone()
            .unwrap_or_else(|| self.workspace().to_owned());
        let settings = &self.settings;
        let mut input = json!({
            "cwd": cwd,
            "prompt": prompt,
            "mode": if read_only { "read" } else { "edit" },
            "permission": settings.claude_permission,
            "allowedTools": settings.claude_allowed_tools,
            "sessionId": session_id.clone().unwrap_or_else(|| self.ports().new_id()),
            "resume": session_id.is_some(),
            "maxTurns": settings.claude_max_turns,
            "maxBudgetUsd": settings.claude_max_budget_usd,
            "mcpConfig": self.ports().claude_mcp_config(&repo, &settings.claude_worker_mcp),
        });
        if let Some(agent) = self.claude_agent_for(item.agent.as_deref()) {
            input["agent"] = json!(agent);
        }
        let run_id = self.ports().run_start(RunKind::Claude, input);
        let started_at = self.iso();
        let Some(item) = self.items.get_mut(id) else {
            return Ok(());
        };
        item.claude_run_id = Some(run_id);
        item.claude_run_pid = None;
        item.claude_run = Some(WorkItemClaudeRun {
            mode: if read_only {
                WorkItemClaudeRunMode::Read
            } else {
                WorkItemClaudeRunMode::Edit
            },
            started_at,
            session_id,
            progress: None,
            interrupted: None,
        });
        Ok(())
    }

    /// Starts the Antigravity run that carries a dispatched item. A later run of the same item
    /// continues the conversation the first run opened.
    pub(super) fn start_agy_run(&mut self, id: &str, prompt: &str) -> Res<()> {
        let item = self.items.get(id).ok_or_else(|| plain("item is gone"))?;
        let read_only = self.is_read_only(item.agent.as_deref());
        let cwd = self.run_cwd(
            id,
            read_only,
            "Việc này chưa có worktree để Antigravity làm.",
        )?;
        let conversation_id = self
            .items
            .get(id)
            .and_then(|item| item.agy_run.as_ref())
            .and_then(|run| run.conversation_id.clone());
        let mut input = json!({ "cwd": cwd, "prompt": prompt });
        if let Some(conversation) = &conversation_id {
            input["conversationId"] = json!(conversation);
        }
        let run_id = self.ports().run_start(RunKind::Agy, input);
        self.agy_run_ids.insert(id.to_owned(), run_id);
        let started_at = self.iso();
        let Some(item) = self.items.get_mut(id) else {
            return Ok(());
        };
        item.agy_run = Some(WorkItemAgyRun {
            mode: if read_only {
                WorkItemAgyRunMode::Read
            } else {
                WorkItemAgyRunMode::Edit
            },
            started_at,
            pid: None,
            progress: None,
            interrupted: None,
            conversation_id,
        });
        Ok(())
    }

    /// Stops an item's Claude Code run in flight, if any, and forgets it. Its progress goes with it.
    pub(super) fn stop_claude_run(&mut self, id: &str) {
        let Some(run_id) = self
            .items
            .get(id)
            .and_then(|item| item.claude_run_id.clone())
        else {
            return;
        };
        self.ports().run_kill(RunKind::Claude, &run_id);
        self.ports().run_forget(RunKind::Claude, &run_id);
        if let Some(item) = self.items.get_mut(id) {
            item.claude_run_id = None;
            item.claude_run_pid = None;
            if let Some(run) = item.claude_run.as_mut() {
                run.progress = None;
            }
        }
    }

    pub(super) fn stop_agy_run(&mut self, id: &str) {
        if let Some(run_id) = self.agy_run_ids.remove(id) {
            self.ports().run_kill(RunKind::Agy, &run_id);
            self.ports().run_forget(RunKind::Agy, &run_id);
        }
        if let Some(run) = self
            .items
            .get_mut(id)
            .and_then(|item| item.agy_run.as_mut())
        {
            run.progress = None;
            run.pid = None;
        }
    }

    fn running_ids(&self, kind: WorkItemAssigneeKind) -> Vec<String> {
        self.items
            .iter()
            .filter(|item| item.assignee.kind == kind && item.status == WorkItemStatus::Running)
            .map(|item| item.id.clone())
            .collect()
    }

    /// On load, each Claude Code run that was running when the board stopped fails as interrupted.
    pub(super) fn recover_claude_runs(&mut self) {
        for id in self.running_ids(WorkItemAssigneeKind::Claude) {
            self.interrupt_claude(&id);
        }
    }

    pub(super) fn recover_agy_runs(&mut self) {
        for id in self.running_ids(WorkItemAssigneeKind::Agy) {
            self.interrupt_agy(&id);
        }
    }

    /// Moves each running Claude Code item along, given its run's state now.
    pub(super) fn reconcile_claude_runs(&mut self) {
        for id in self.running_ids(WorkItemAssigneeKind::Claude) {
            let run_id = self
                .items
                .get(&id)
                .and_then(|item| item.claude_run_id.clone());
            let view = run_id.and_then(|run| self.ports().run_view(RunKind::Claude, &run));
            match view {
                None => self.interrupt_claude(&id),
                Some(view) if view["state"] == "running" => self.observe_claude_run(&id, &view),
                Some(view) => self.settle_claude_run(&id, &view),
            }
        }
    }

    /// A run still going: its progress, and once the CLI has opened the session, the id a follow-up resumes.
    fn observe_claude_run(&mut self, id: &str, view: &Value) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        let pid_known = item.claude_run_pid.is_some();
        let Some(run) = item.claude_run.as_mut() else {
            return;
        };
        let opened = run.session_id.is_none() && view["started"] == true;
        let progress = text(view, "progress");
        let progress_changed = progress.is_some() && progress != run.progress;
        // A run started through the Rust stub has no pid at start; it arrives with a later view.
        let pid = number(view, "pid");
        let pid_arrived = !pid_known && pid.is_some();
        if !opened && !progress_changed && !pid_arrived {
            return;
        }
        if opened {
            run.session_id = text(view, "sessionId");
        }
        if progress.is_some() {
            run.progress = progress;
        }
        if pid_arrived {
            item.claude_run_pid = pid;
        }
        if opened || pid_arrived {
            self.commit();
        } else {
            self.publish_run_progress();
        }
    }

    /// A run that ended: its result goes to review; a failure, a timeout or a stop fails the item with the reason.
    fn settle_claude_run(&mut self, id: &str, view: &Value) {
        let run_id = self
            .items
            .get(id)
            .and_then(|item| item.claude_run_id.clone());
        if let Some(run_id) = run_id {
            self.ports().run_forget(RunKind::Claude, &run_id);
        }
        if let Some(item) = self.items.get_mut(id) {
            item.claude_run_id = None;
            item.claude_run_pid = None;
            if let Some(run) = item.claude_run.as_mut() {
                run.progress = None;
            }
        }
        match view["state"].as_str() {
            Some("finished") => {
                let result = text(view, "result").map(|r| clip(&r, WORK_ITEM_RESULT_MAX_CHARS));
                self.move_to_review(id, result, "Claude Code đã chạy xong.");
            }
            Some("timeout") => self.fail(id, reason::CLAUDE_TIMEOUT, None),
            Some("killed") => self.fail(id, reason::MARKED_FAILED, None),
            _ => {
                let detail = text(view, "error").unwrap_or_else(|| "không rõ lý do".to_owned());
                self.fail(id, &reason::claude_failed(&detail), Some(&detail));
            }
        }
    }

    /// A Claude Code run the board no longer follows. The item fails with the interrupted reason, so
    /// "Gửi tiếp" resumes its session; a failed item holds no agent slot, unlike a waiting one.
    fn interrupt_claude(&mut self, id: &str) {
        if let Some(item) = self.items.get_mut(id) {
            item.claude_run_id = None;
            item.claude_run_pid = None;
            if let Some(run) = item.claude_run.as_mut() {
                run.progress = None;
                run.interrupted = Some(true);
            }
        }
        self.fail(id, reason::CLAUDE_INTERRUPTED, None);
    }

    pub(super) fn reconcile_agy_runs(&mut self) {
        for id in self.running_ids(WorkItemAssigneeKind::Agy) {
            let run_id = self.agy_run_ids.get(&id).cloned();
            let view = run_id.and_then(|run| self.ports().run_view(RunKind::Agy, &run));
            match view {
                None => self.interrupt_agy(&id),
                Some(view) if view["state"] == "running" => self.observe_agy_run(&id, &view),
                Some(view) => self.settle_agy_run(&id, &view),
            }
        }
    }

    fn observe_agy_run(&mut self, id: &str, view: &Value) {
        let Some(run) = self
            .items
            .get_mut(id)
            .and_then(|item| item.agy_run.as_mut())
        else {
            return;
        };
        let conversation = text(view, "conversationId");
        let conversation_changed = conversation.is_some() && conversation != run.conversation_id;
        if conversation_changed {
            run.conversation_id = conversation;
        }
        let progress = text(view, "progress");
        let progress_changed = progress.is_some() && progress != run.progress;
        if progress_changed {
            run.progress = progress;
        }
        // A run started through the Rust stub has no pid at start; it arrives with a later view.
        let pid = number(view, "pid");
        let pid_arrived = run.pid.is_none() && pid.is_some();
        if pid_arrived {
            run.pid = pid;
        }
        if conversation_changed || pid_arrived {
            self.publish_state();
        } else if progress_changed {
            self.publish_run_progress();
        }
    }

    fn settle_agy_run(&mut self, id: &str, view: &Value) {
        if let Some(run_id) = self.agy_run_ids.remove(id) {
            self.ports().run_forget(RunKind::Agy, &run_id);
        }
        if let Some(run) = self
            .items
            .get_mut(id)
            .and_then(|item| item.agy_run.as_mut())
        {
            run.progress = None;
            run.pid = None;
            if let Some(conversation) = text(view, "conversationId") {
                run.conversation_id = Some(conversation);
            }
        }
        match view["state"].as_str() {
            Some("finished") => {
                let result = text(view, "result").map(|r| clip(&r, WORK_ITEM_RESULT_MAX_CHARS));
                self.move_to_review(id, result, "Antigravity đã chạy xong.");
            }
            Some("timeout") => self.fail(id, "Antigravity chạy quá lâu nên đã dừng.", None),
            Some("killed") => self.fail(id, reason::MARKED_FAILED, None),
            _ => {
                let detail = text(view, "error").unwrap_or_else(|| "không rõ lý do".to_owned());
                self.fail(
                    id,
                    &format!("Antigravity dừng lỗi: {detail}"),
                    Some(&detail),
                );
            }
        }
    }

    fn interrupt_agy(&mut self, id: &str) {
        self.agy_run_ids.remove(id);
        if let Some(run) = self
            .items
            .get_mut(id)
            .and_then(|item| item.agy_run.as_mut())
        {
            run.progress = None;
            run.pid = None;
            run.interrupted = Some(true);
        }
        self.fail(
            id,
            "Board khởi động lại khi Antigravity đang chạy. Gửi tiếp để chạy lại.",
            None,
        );
    }
}

impl WorkItemService {
    /// Run output arrives in bursts: one status pass covers each burst.
    pub(super) fn on_run_change(&self) {
        use std::sync::atomic::Ordering;
        if self.core.claude_notify_pending.swap(true, Ordering::SeqCst) {
            return;
        }
        self.core.hub.arm(
            super::CLAUDE_PROGRESS_MS,
            super::timers::TimerKind::ClaudeProgress,
        );
    }
}
