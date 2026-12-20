//! Cloud handoff (push, pull, close an Issue), delivery probes, and the periodic refresh of both.
//! Every git, gh and PowerShell call goes through `Ports::run_command`, driven by the pa-domain step machines.

use std::collections::HashSet;
use std::sync::Arc;

use pa_domain::company::work_items::cloud::{
    OrchestratorComments, cloud_state_name, cloud_todo_pending, count_uncommitted_files,
    missing_cloud_branch, parse_fast_handoff_result, parse_open_cloud_issues,
    parse_orchestrator_comments, update_cloud_handoff,
};
use pa_domain::company::work_items::delivery::{
    DeliveryProbeOutcome, ProbeDelivery, fetch_origin_plan, fetch_succeeded, same_delivery,
    to_delivery,
};
use pa_domain::company::work_items::js::{js_trim, utf16_slice};
use pa_domain::company::work_items::model::{StoredWorkItem, make_event};
use pa_domain::company::work_items::worktree::{CommandPlan, CommandResult, Step};
use pa_protocol::messages::{
    WorkItemCloud, WorkItemCloudIssue, WorkItemCloudIssueState, WorkItemCloudState,
    WorkItemEventKind, WorkItemStatus, WorkItemWorktree,
};
use serde_json::Value;

use super::args::{ById, CloseIssue};
use super::errors::{Res, refuse};
use super::items::ItemRef;
use super::rules::push_event;
use super::state::State;
use super::timers::TimerKind;
use super::{
    CLOUD_GH_TIMEOUT_MS, CLOUD_GIT_TIMEOUT_MS, CLOUD_ISSUE_CHECK_MS, CLOUD_REPOSITORY,
    DELIVERY_CHECK_MS, DELIVERY_FETCH_MS, FAST_HANDOFF_TIMEOUT_MS, WorkItemService,
};

fn plan(file: &str, args: &[&str], cwd: &str, timeout_ms: u64) -> CommandPlan {
    CommandPlan {
        file: file.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: cwd.to_owned(),
        timeout_ms,
    }
}

/// `stderr || stdout`, or the fallback when both are empty.
fn failure_text(result: &CommandResult, fallback: &str) -> String {
    if !result.stderr.is_empty() {
        result.stderr.clone()
    } else if !result.stdout.is_empty() {
        result.stdout.clone()
    } else {
        fallback.to_owned()
    }
}

fn dirty_message(count: usize) -> String {
    format!(
        "Worktree còn {count} file chưa commit: commit hẹp đúng file của việc trước rồi mới đẩy lên cloud."
    )
}

/// What the issue's comments and state say about a cloud run.
struct CloudStatus {
    state: WorkItemCloudState,
    summary: Option<String>,
    log_url: Option<String>,
}

/// The wire text of a state change, as one history line.
fn cloud_state_event(cloud: &WorkItemCloud) -> String {
    match cloud.state {
        WorkItemCloudState::NoChanges => {
            format!("Không có thay đổi cloud mới cho Issue #{}.", cloud.issue)
        }
        WorkItemCloudState::WaitingClean => {
            "Worktree còn thay đổi; chưa kéo kết quả cloud.".to_owned()
        }
        WorkItemCloudState::Diverged => {
            "Nhánh cloud và nhánh máy đã rẽ nhánh; chưa kéo kết quả.".to_owned()
        }
        WorkItemCloudState::Pulled => {
            format!("Đã kéo kết quả cloud về (omp/issue-{}).", cloud.issue)
        }
        state => cloud
            .reason
            .clone()
            .unwrap_or_else(|| format!("Trạng thái cloud: {}.", cloud_state_name(state))),
    }
}

/// The checkout of an item whose worktree is still on disk.
fn present_worktree(st: &State, item: &StoredWorkItem) -> Option<WorkItemWorktree> {
    item.worktree
        .as_ref()
        .filter(|worktree| !item.worktree_removed && st.ports().worktree_exists(worktree))
        .cloned()
}

impl WorkItemService {
    async fn run_cloud(&self, plan: CommandPlan) -> CommandResult {
        self.core.ports.run_command(plan).await
    }

    // --- push, pull, close ---------------------------------------------------------------------

    /// Hands a stopped item's worktree to the cloud: commits HANDOFF.md, then opens the Issue.
    pub(super) async fn push_to_cloud(self: &Arc<Self>, command: ById) -> Res<Value> {
        let (item_ref, worktree, handoff_item, sequence, text, repo) = {
            let st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let item = st.require_item(&command.id)?;
            if item.cloud.is_some() {
                return Err(refuse(
                    "cloud_already_linked",
                    "Việc này đã có Issue cloud.",
                ));
            }
            if matches!(
                item.status,
                WorkItemStatus::Queued | WorkItemStatus::Running
            ) {
                return Err(refuse(
                    "work_item_busy",
                    "Chỉ có thể đẩy việc chưa chạy hoặc đã dừng lên cloud.",
                ));
            }
            let Some(worktree) = present_worktree(&st, item) else {
                return Err(refuse(
                    "cloud_worktree_missing",
                    "Không còn worktree của việc để bàn giao.",
                ));
            };
            let wire = st.wire(item, &st.view());
            (
                st.items.item_ref(&item.id),
                worktree,
                wire,
                item.sequence,
                item.text.clone(),
                item.repo
                    .clone()
                    .unwrap_or_else(|| self.core.workspace.clone()),
            )
        };
        let path = worktree.path.clone();
        self.require_clean(&path, "Không đọc được trạng thái worktree.")
            .await?;
        let at = self.st().iso();
        let existing = self
            .core
            .ports
            .read_handoff(&path)
            .await
            .map_err(super::errors::Refusal::from)?;
        let handoff = update_cloud_handoff(existing.as_deref(), &handoff_item, &at);
        self.core
            .ports
            .write_handoff(&path, &handoff)
            .await
            .map_err(super::errors::Refusal::from)?;
        self.commit_handoff(&path, sequence).await?;
        self.require_clean(&path, "Không xác nhận được worktree sạch.")
            .await?;
        let result = self
            .run_fast_handoff(&path, sequence, &text, &handoff_item)
            .await;
        let issue = parse_fast_handoff_result(&result)
            .map_err(|error| refuse("cloud_handoff_failed", error))?;
        {
            let mut st = self.st();
            let linked = item_ref
                .as_ref()
                .is_some_and(|item| st.items.is_current(item));
            if linked && let Some(item) = st.items.get_mut(&command.id) {
                item.cloud = Some(WorkItemCloud {
                    issue: issue.issue,
                    url: issue.url,
                    branch: worktree.branch.clone(),
                    repo,
                    state: WorkItemCloudState::Running,
                    started_at: at.clone(),
                    summary: None,
                    log_url: None,
                    reason: None,
                });
                let note = format!("Đã đẩy lên cloud: Issue #{}.", issue.issue);
                push_event(
                    item,
                    make_event(&at, WorkItemEventKind::Status, Some(&note)),
                );
            }
            st.remember(&command.request_id, "");
            st.commit();
        }
        self.flush().await?;
        Ok(Value::Null)
    }

    /// Runs the fast-handoff script in the worktree, which opens the item's cloud Issue.
    async fn run_fast_handoff(
        &self,
        path: &str,
        sequence: i64,
        text: &str,
        handoff_item: &pa_protocol::messages::WorkItem,
    ) -> CommandResult {
        let title = format!(
            "#{sequence} {}",
            utf16_slice(&collapse_spaces(text), 0, Some(80))
        );
        let script = self.core.ports.fast_handoff_script();
        self.run_cloud(plan(
            "powershell.exe",
            &[
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                &script,
                "-TaskTitle",
                &title,
                "-TodoPending",
                &cloud_todo_pending(handoff_item),
            ],
            path,
            FAST_HANDOFF_TIMEOUT_MS,
        ))
        .await
    }

    /// Refuses unless `git status` shows no uncommitted file in the worktree.
    async fn require_clean(&self, path: &str, unreadable: &str) -> Res<()> {
        let status = self
            .run_cloud(plan(
                "git",
                &["status", "--porcelain", "--untracked-files=all"],
                path,
                CLOUD_GIT_TIMEOUT_MS,
            ))
            .await;
        if status.code != 0 {
            return Err(refuse(
                "cloud_status_failed",
                failure_text(&status, unreadable),
            ));
        }
        let dirty = count_uncommitted_files(&status.stdout, false);
        if dirty > 0 {
            return Err(refuse("cloud_worktree_dirty", dirty_message(dirty)));
        }
        Ok(())
    }

    /// Adds and commits HANDOFF.md alone, so the work the user left uncommitted is never swept in.
    async fn commit_handoff(&self, path: &str, sequence: i64) -> Res<()> {
        let add = self
            .run_cloud(plan(
                "git",
                &["add", "--", "HANDOFF.md"],
                path,
                CLOUD_GIT_TIMEOUT_MS,
            ))
            .await;
        if add.code != 0 {
            return Err(refuse(
                "cloud_handoff_commit_failed",
                failure_text(&add, "Không thêm được HANDOFF.md."),
            ));
        }
        let message = format!("docs(handoff): bàn giao #{sequence} lên cloud");
        let commit = self
            .run_cloud(plan(
                "git",
                &["commit", "--only", "-m", &message, "--", "HANDOFF.md"],
                path,
                CLOUD_GIT_TIMEOUT_MS,
            ))
            .await;
        if commit.code != 0 {
            return Err(refuse(
                "cloud_handoff_commit_failed",
                failure_text(&commit, "Không commit được HANDOFF.md."),
            ));
        }
        Ok(())
    }

    /// Fetches a finished cloud branch, then performs only a safe fast-forward into the worktree.
    pub(super) async fn pull_cloud(self: &Arc<Self>, command: ById) -> Res<Value> {
        let item_ref = {
            let st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            let item = st.require_item(&command.id)?;
            let state = item.cloud.as_ref().map(|cloud| cloud.state);
            if !matches!(
                state,
                Some(
                    WorkItemCloudState::Finished
                        | WorkItemCloudState::WaitingClean
                        | WorkItemCloudState::Diverged
                )
            ) {
                return Err(refuse(
                    "cloud_pull_unavailable",
                    "Chỉ có thể kéo kết quả cloud đã hoàn tất.",
                ));
            }
            st.items.item_ref(&item.id)
        };
        if let Some(item_ref) = item_ref {
            self.pull_cloud_item(&item_ref, true).await?;
        }
        self.st().remember(&command.request_id, "");
        Ok(Value::Null)
    }

    /// Closes an open handoff Issue no item holds, so it leaves the "Trên cloud" lane. Only the Issue
    /// is closed: its `omp/issue-N` branch stays on origin, so a finished run can still be fetched.
    pub(super) async fn close_cloud_issue(self: &Arc<Self>, command: CloseIssue) -> Res<Value> {
        {
            let st = self.st();
            if st.replay(&command.request_id).is_some() {
                return Ok(Value::Null);
            }
            if !st
                .cloud_issues
                .iter()
                .any(|issue| issue.issue == command.issue)
            {
                return Err(refuse(
                    "cloud_issue_unknown",
                    format!("Issue #{} không nằm trong cột Trên cloud.", command.issue),
                ));
            }
        }
        let number = command.issue.to_string();
        let comment = format!(
            "Đóng từ Agent Board. Nhánh omp/issue-{} vẫn giữ.",
            command.issue
        );
        let result = self
            .run_cloud(plan(
                "gh",
                &[
                    "issue",
                    "close",
                    &number,
                    "-R",
                    CLOUD_REPOSITORY,
                    "--comment",
                    &comment,
                ],
                &self.core.workspace,
                CLOUD_GH_TIMEOUT_MS,
            ))
            .await;
        if result.code != 0 {
            let detail = if result.stderr.is_empty() {
                &result.stdout
            } else {
                &result.stderr
            };
            return Err(refuse(
                "cloud_issue_close_failed",
                format!(
                    "Không đóng được Issue #{}: {}",
                    command.issue,
                    utf16_slice(js_trim(detail), 0, Some(200))
                ),
            ));
        }
        let mut st = self.st();
        st.cloud_issues.retain(|issue| issue.issue != command.issue);
        st.remember(&command.request_id, "");
        st.commit();
        Ok(Value::Null)
    }

    /// Fetches the cloud branch of one item and fast-forwards its worktree when that is safe. A
    /// manual pull reports each obstacle; an automatic one stays quiet and tries again later.
    async fn pull_cloud_item(self: &Arc<Self>, item: &ItemRef, manual: bool) -> Res<()> {
        let (cloud, worktree) = {
            let st = self.st();
            let Some(entry) = st.items.get(&item.id) else {
                return Ok(());
            };
            let Some(cloud) = entry.cloud.clone() else {
                return Err(refuse(
                    "cloud_pull_unavailable",
                    "Việc này chưa có Issue cloud.",
                ));
            };
            (cloud, present_worktree(&st, entry))
        };
        let Some(worktree) = worktree else {
            if manual {
                return Err(refuse(
                    "cloud_worktree_missing",
                    "Không còn worktree của việc để kéo kết quả.",
                ));
            }
            return Ok(());
        };
        let path = worktree.path.clone();
        let branch = format!("omp/issue-{}", cloud.issue);
        let fetch = self
            .run_cloud(plan(
                "git",
                &["fetch", "origin", &branch],
                &path,
                CLOUD_GIT_TIMEOUT_MS,
            ))
            .await;
        if fetch.code != 0 {
            if missing_cloud_branch(&format!("{}\n{}", fetch.stderr, fetch.stdout)) {
                let reason = format!("Không có nhánh cloud mới để kéo ({branch}).");
                return self
                    .update_cloud_state(
                        item,
                        with_state(&cloud, WorkItemCloudState::NoChanges, Some(reason)),
                    )
                    .await;
            }
            if manual {
                return Err(refuse(
                    "cloud_fetch_failed",
                    failure_text(&fetch, "Không fetch được nhánh cloud."),
                ));
            }
            return Ok(());
        }
        let status = self
            .run_cloud(plan(
                "git",
                &["status", "--porcelain", "--untracked-files=all"],
                &path,
                CLOUD_GIT_TIMEOUT_MS,
            ))
            .await;
        if status.code != 0 {
            if manual {
                return Err(refuse(
                    "cloud_status_failed",
                    failure_text(&status, "Không đọc được trạng thái worktree."),
                ));
            }
            return Ok(());
        }
        if count_uncommitted_files(&status.stdout, true) > 0 {
            let reason = "Worktree còn file chưa commit: commit hoặc dọn rồi bấm Kéo về".to_owned();
            return self
                .update_cloud_state(
                    item,
                    with_state(&cloud, WorkItemCloudState::WaitingClean, Some(reason)),
                )
                .await;
        }
        self.fast_forward(item, &cloud, &path, &branch, manual)
            .await
    }

    async fn fast_forward(
        self: &Arc<Self>,
        item: &ItemRef,
        cloud: &WorkItemCloud,
        path: &str,
        branch: &str,
        manual: bool,
    ) -> Res<()> {
        let merge = self
            .run_cloud(plan(
                "git",
                &["-C", path, "merge", "--ff-only", "FETCH_HEAD"],
                path,
                CLOUD_GIT_TIMEOUT_MS,
            ))
            .await;
        if merge.code != 0 {
            let output = format!("{}\n{}", merge.stderr, merge.stdout).to_lowercase();
            let diverged = [
                "not possible to fast-forward",
                "not a fast-forward",
                "non-fast-forward",
            ]
            .iter()
            .any(|needle| output.contains(needle));
            if diverged {
                let reason = format!(
                    "Nhánh cloud và nhánh máy đã rẽ nhánh: gộp tay git -C {path} merge origin/{branch}"
                );
                return self
                    .update_cloud_state(
                        item,
                        with_state(cloud, WorkItemCloudState::Diverged, Some(reason)),
                    )
                    .await;
            }
            if manual {
                return Err(refuse(
                    "cloud_merge_failed",
                    failure_text(&merge, "Không merge được nhánh cloud."),
                ));
            }
            return Ok(());
        }
        self.update_cloud_state(item, with_state(cloud, WorkItemCloudState::Pulled, None))
            .await?;
        {
            let mut st = self.st();
            st.last_fetch.remove(&cloud.repo);
            st.fetched_at.remove(&cloud.repo);
        }
        Box::pin(self.refresh_deliveries()).await
    }

    async fn update_cloud_state(&self, item: &ItemRef, cloud: WorkItemCloud) -> Res<()> {
        {
            let mut st = self.st();
            if !st.items.is_current(item) {
                return Ok(());
            }
            let at = st.iso();
            let note = cloud_state_event(&cloud);
            let Some(entry) = st.items.get_mut(&item.id) else {
                return Ok(());
            };
            entry.cloud = Some(cloud);
            push_event(
                entry,
                make_event(&at, WorkItemEventKind::Status, Some(&note)),
            );
            st.commit();
        }
        self.flush().await
    }

    // --- delivery and the periodic refresh -----------------------------------------------------

    /// Arms the delivery check; the next one is armed when it ends.
    pub(super) fn schedule_delivery_check(&self, ms: u64) {
        if self.core.is_disposed() {
            return;
        }
        let mut st = self.st();
        if let Some(timer) = st.delivery_timer.take() {
            self.core.hub.cancel(timer);
        }
        st.delivery_timer = Some(self.core.hub.arm(ms, TimerKind::Delivery));
    }

    /// The delivery timer fired: refresh, then arm the next check whatever happened.
    pub(super) fn run_delivery_check(&self) {
        self.st().delivery_timer = None;
        self.core.spawn(|service| async move {
            let _ = service.refresh_deliveries().await;
            service.schedule_delivery_check(DELIVERY_CHECK_MS);
        });
    }

    /// Reads where each item's branch stands (uncommitted in its worktree, on its branch, on
    /// origin/staging, in origin/main) and publishes what changed. Origin is fetched at most every few
    /// minutes per repo; `checkedAt` is the last successful fetch, so a failing fetch shows as an
    /// aging time rather than a fresh verdict. A branch that no longer exists drops its delivery.
    pub(super) async fn refresh_deliveries(self: &Arc<Self>) -> Res<()> {
        let tracked: Vec<(ItemRef, String)> = {
            let st = self.st();
            st.items
                .iter()
                .filter(|item| item.worktree.is_some())
                .filter_map(|item| {
                    let repo = item
                        .repo
                        .clone()
                        .unwrap_or_else(|| self.core.workspace.clone());
                    Some((st.items.item_ref(&item.id)?, repo))
                })
                .collect()
        };
        let mut seen: HashSet<&String> = HashSet::new();
        for (_, repo) in &tracked {
            if seen.insert(repo) {
                self.fetch_origin(repo).await;
            }
        }
        let mut changed = false;
        for (item, repo) in &tracked {
            if self.core.is_disposed() {
                return Ok(());
            }
            changed |= self.probe_item(item, repo).await;
        }
        if changed {
            self.st().commit();
        }
        self.refresh_cloud().await
    }

    async fn fetch_origin(&self, repo: &str) {
        {
            let st = self.st();
            if st.now() - st.last_fetch.get(repo).copied().unwrap_or(0)
                < i64::try_from(DELIVERY_FETCH_MS).unwrap_or(i64::MAX)
            {
                return;
            }
        }
        let result = self.run_cloud(fetch_origin_plan(repo)).await;
        if fetch_succeeded(&result) {
            let mut st = self.st();
            let (now, iso) = (st.now(), st.iso());
            st.last_fetch.insert(repo.to_owned(), now);
            st.fetched_at.insert(repo.to_owned(), iso);
        }
    }

    /// Probes one item's branch. True when the item's delivery changed.
    async fn probe_item(&self, item: &ItemRef, repo: &str) -> bool {
        let (worktree, present, fetched_at) = {
            let st = self.st();
            let Some(entry) = st.items.get(&item.id).filter(|_| st.items.is_current(item)) else {
                return false;
            };
            let (Some(worktree), Some(fetched_at)) =
                (entry.worktree.clone(), st.fetched_at.get(repo).cloned())
            else {
                return false;
            };
            let present = !entry.worktree_removed && st.ports().worktree_exists(&worktree);
            (worktree, present, fetched_at)
        };
        let mut machine = ProbeDelivery::new(repo, &worktree, present);
        let mut last: Option<CommandResult> = None;
        let outcome = loop {
            match machine.step(last.as_ref()) {
                Step::Run(next) => last = Some(self.run_cloud(next).await),
                Step::Done(outcome) => break outcome,
            }
        };
        let next = match outcome {
            DeliveryProbeOutcome::Unknown => return false,
            DeliveryProbeOutcome::Gone => None,
            DeliveryProbeOutcome::Facts(facts) => Some(to_delivery(&facts, &fetched_at)),
        };
        let mut st = self.st();
        if !st.items.is_current(item) {
            return false;
        }
        let Some(entry) = st.items.get_mut(&item.id) else {
            return false;
        };
        if same_delivery(entry.delivery.as_ref(), next.as_ref()) {
            return false;
        }
        entry.delivery = next;
        true
    }

    /// Follows each running cloud run, pulls the ones that finished, and refreshes the open Issues lane.
    async fn refresh_cloud(self: &Arc<Self>) -> Res<()> {
        if self.core.is_disposed() {
            return Ok(());
        }
        let running: Vec<(ItemRef, i64)> = {
            let st = self.st();
            st.items
                .iter()
                .filter_map(|item| {
                    let cloud = item
                        .cloud
                        .as_ref()
                        .filter(|cloud| cloud.state == WorkItemCloudState::Running)?;
                    Some((st.items.item_ref(&item.id)?, cloud.issue))
                })
                .collect()
        };
        let mut completed: Vec<ItemRef> = Vec::new();
        let mut changed = false;
        for (item, issue) in running {
            let Some(status) = self.cloud_issue_status(issue).await else {
                continue;
            };
            if status.state == WorkItemCloudState::Running {
                continue;
            }
            changed |= self.settle_cloud(&item, &status, &mut completed);
        }
        if changed {
            self.st().commit();
            self.flush().await?;
        }
        for item in &completed {
            self.pull_cloud_item(item, false).await?;
        }
        self.refresh_open_issues().await;
        Ok(())
    }

    /// Records a run that ended on its item. False when the item is gone.
    fn settle_cloud(
        &self,
        item: &ItemRef,
        status: &CloudStatus,
        completed: &mut Vec<ItemRef>,
    ) -> bool {
        let mut st = self.st();
        if !st.items.is_current(item) {
            return false;
        }
        let at = st.iso();
        let Some(entry) = st.items.get_mut(&item.id) else {
            return false;
        };
        let Some(cloud) = entry.cloud.as_mut() else {
            return false;
        };
        cloud.state = status.state;
        if status.summary.is_some() {
            cloud.summary.clone_from(&status.summary);
        }
        if status.log_url.is_some() {
            cloud.log_url.clone_from(&status.log_url);
        }
        let issue = cloud.issue;
        if status.state == WorkItemCloudState::Finished {
            push_event(
                entry,
                make_event(
                    &at,
                    WorkItemEventKind::Status,
                    Some(&format!("Cloud hoàn tất Issue #{issue}.")),
                ),
            );
            completed.push(item.clone());
        } else {
            push_event(
                entry,
                make_event(
                    &at,
                    WorkItemEventKind::Status,
                    Some(&format!("Issue cloud #{issue} đã đóng.")),
                ),
            );
        }
        true
    }

    async fn refresh_open_issues(&self) {
        {
            let st = self.st();
            let due = st.cloud_issue_fetched_at.is_none_or(|at| {
                st.now() - at >= i64::try_from(CLOUD_ISSUE_CHECK_MS).unwrap_or(i64::MAX)
            });
            if !due {
                return;
            }
        }
        let Some(issues) = self.fetch_open_cloud_issues().await else {
            return;
        };
        let mut st = self.st();
        st.cloud_issue_fetched_at = Some(st.now());
        if issues == st.cloud_issues {
            return;
        }
        st.cloud_issues = issues;
        st.commit();
    }

    /// Where a cloud run stands: finished by an orchestrator comment, closed, still open, or unknown.
    async fn cloud_issue_status(&self, issue: i64) -> Option<CloudStatus> {
        match self.read_orchestrator_comments(issue).await {
            OrchestratorComments::Malformed => return None,
            OrchestratorComments::Found(comment) => {
                return Some(CloudStatus {
                    state: WorkItemCloudState::Finished,
                    summary: Some(comment.summary),
                    log_url: comment.log_url,
                });
            }
            OrchestratorComments::NoMarker => {}
        }
        let path = format!("repos/{CLOUD_REPOSITORY}/issues/{issue}");
        let result = self
            .run_cloud(plan(
                "gh",
                &["api", &path],
                &self.core.workspace,
                CLOUD_GH_TIMEOUT_MS,
            ))
            .await;
        if result.code != 0 {
            return None;
        }
        let record: Value = serde_json::from_str(&result.stdout).ok()?;
        let state = match record["state"].as_str()? {
            "closed" => WorkItemCloudState::Closed,
            "open" => WorkItemCloudState::Running,
            _ => return None,
        };
        Some(CloudStatus {
            state,
            summary: None,
            log_url: None,
        })
    }

    async fn read_orchestrator_comments(&self, issue: i64) -> OrchestratorComments {
        let path = format!("repos/{CLOUD_REPOSITORY}/issues/{issue}/comments");
        let result = self
            .run_cloud(plan(
                "gh",
                &["api", "--paginate", "--slurp", &path],
                &self.core.workspace,
                CLOUD_GH_TIMEOUT_MS,
            ))
            .await;
        if result.code == 0 {
            parse_orchestrator_comments(&result.stdout)
        } else {
            OrchestratorComments::Malformed
        }
    }

    async fn fetch_open_cloud_issues(&self) -> Option<Vec<WorkItemCloudIssue>> {
        let result = self
            .run_cloud(plan(
                "gh",
                &[
                    "issue",
                    "list",
                    "-R",
                    CLOUD_REPOSITORY,
                    "--state",
                    "open",
                    "--search",
                    "[Handoff] in:title",
                    "--json",
                    "number,title,url,createdAt,body",
                ],
                &self.core.workspace,
                CLOUD_GH_TIMEOUT_MS,
            ))
            .await;
        if result.code != 0 {
            return None;
        }
        let linked: HashSet<i64> = {
            let st = self.st();
            st.items
                .iter()
                .filter_map(|item| item.cloud.as_ref().map(|cloud| cloud.issue))
                .collect()
        };
        let mut issues = parse_open_cloud_issues(&result.stdout, &linked)?;
        for issue in &mut issues {
            if matches!(
                self.read_orchestrator_comments(issue.issue).await,
                OrchestratorComments::Found(_)
            ) {
                issue.state = WorkItemCloudIssueState::Finished;
            }
        }
        Some(issues)
    }
}

/// The cloud record with a new state and reason; the reason is dropped when there is none.
fn with_state(
    cloud: &WorkItemCloud,
    state: WorkItemCloudState,
    reason: Option<String>,
) -> WorkItemCloud {
    WorkItemCloud {
        state,
        reason,
        ..cloud.clone()
    }
}

/// `text.replace(/\s+/g, ' ').trim()`.
fn collapse_spaces(text: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for ch in text.chars() {
        if pa_domain::company::work_items::js::is_js_space(ch) {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(ch);
    }
    out
}
