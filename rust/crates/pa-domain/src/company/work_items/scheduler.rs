//! Port of `server/src/company/workItems/workItemScheduler.ts` (tests:
//! `server/__tests__/workItemScheduler.test.ts`, ported in `scheduler_tests.rs`): decides whether
//! one ready work item may start now, and on which member. Pure: the service gathers the members,
//! the running items, the capacity limits and the free memory, then applies the decision.
//!
//! Rules (as in Node):
//! - Every running item holds one member and counts toward the folder's parallel limit.
//! - An editing item takes its areas and its checkout; two running editing items may share neither.
//!   A read-only item takes neither.
//! - A member busy with work the board did not send locks its checkout for editing items.
//! - An explicit assignee runs only when it is free and not held.
//! - An auto item picks a free member that serves its repo, by tier, else opens a session when the
//!   caps and free RAM allow, else waits with the reason. A subagent other than `task` runs only in
//!   an omp session.
//! - A new session for an editing item is isolated in its own worktree.

use pa_protocol::messages::{
    CompanyRole, SquadSettingsEngineWorker, WorkItemAssignee, WorkItemAssigneeKind,
    WorkItemBlocker, WorkItemBlockerKind,
};

use super::dispatch_prompt::DEFAULT_AGENT;
use super::graph::blocker_reason;
use super::js::{locale_compare, to_fixed};
use super::settings::GIB;

/// One queued or running item, as the scheduler reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerItem {
    /// The item's #n.
    pub sequence: i64,
    /// Its assignee kind.
    pub kind: WorkItemAssigneeKind,
    /// Member key of a herdr or session assignee; `None` for auto, new-session and claude items.
    pub member_key: Option<String>,
    /// Canonical repo or checkout the item works in; the folder root when the item names none.
    pub repo: String,
    /// The item's company role.
    pub role: Option<CompanyRole>,
    /// Whether the item only reads.
    pub read_only: bool,
    /// The code areas it edits.
    pub areas: Vec<String>,
    /// Keeps the selected checkout as the CLI cwd and locks it while the item is live.
    pub in_place: bool,
    /// Omp subagent the item runs under. `None` and the default worker take any member.
    pub agent: Option<String>,
}

/// One herdr pane or omp session the squad could send an item to.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerMember {
    /// `herdr:<paneId>` or `session:<sessionId>`.
    pub key: String,
    /// The member as an assignee.
    pub assignee: WorkItemAssignee,
    /// The checkout the member runs in, when it reports one.
    pub cwd: Option<String>,
    /// The session's role. `None` for a herdr pane, which fits any role.
    pub role: Option<CompanyRole>,
    /// The user's role note for this member, if any.
    pub note: Option<String>,
    /// Whether the member reads as idle this pass.
    pub free: bool,
    /// Whether the member is known to be working or waiting on input this pass.
    pub busy: bool,
    /// The repo the squad opened this session for; `None` when the board did not open it.
    pub squad_repo: Option<String>,
}

/// An active item or preparation that reserves scheduler capacity.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerHold {
    /// The member the hold occupies.
    pub member_key: String,
    /// The holding item's #n.
    pub sequence: i64,
    /// Whether the holding item only reads.
    pub read_only: bool,
    /// Its areas.
    pub areas: Vec<String>,
    /// The repo the holding item works in, as `SchedulerItem::repo` names it.
    pub repo: String,
    /// The holding member's checkout, if known.
    pub checkout: Option<String>,
}

/// Everything a decision reads, gathered once per call by the service.
#[derive(Debug, Clone, PartialEq)]
pub struct SchedulerContext {
    /// Every member the squad could use.
    pub members: Vec<SchedulerMember>,
    /// Every active hold.
    pub holds: Vec<SchedulerHold>,
    /// The folder's parallel cap.
    pub max_parallel: i64,
    /// The per-repo cap.
    pub max_per_repo: i64,
    /// The squad session cap.
    pub max_squad_sessions: i64,
    /// Live sessions the squad opened.
    pub squad_sessions_open: i64,
    /// Free RAM, in bytes.
    pub free_bytes: f64,
    /// The free-RAM threshold, in bytes.
    pub min_free_bytes: f64,
    /// Claude Code runs in flight. Each also holds a slot in the folder cap.
    pub claude_runs_open: i64,
    /// The Claude run cap.
    pub max_claude_runs: i64,
    /// Antigravity runs in flight.
    pub agy_runs_open: i64,
    /// The agy run cap.
    pub max_agy_runs: i64,
    /// CLI used for auto worker assignments.
    pub engine_worker: SquadSettingsEngineWorker,
}

/// What the service should do with a ready item.
#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerDecision {
    /// Send the item to this member.
    Use {
        /// The chosen member.
        member: SchedulerMember,
    },
    /// Open a new session with `role` in `cwd`; with `isolate`, in a new worktree of `cwd`'s repo.
    Open {
        /// Where to open it.
        cwd: String,
        /// The session's role.
        role: CompanyRole,
        /// Whether to make a worktree first.
        isolate: bool,
    },
    /// Start one Claude Code run in `cwd` (an editing run gets its own worktree).
    Claude {
        /// The repo.
        cwd: String,
        /// Whether the run only reads.
        read_only: bool,
    },
    /// Start one Antigravity run, in the repo or an editing worktree.
    Agy {
        /// The repo.
        cwd: String,
        /// Whether the run only reads.
        read_only: bool,
    },
    /// Wait, with the blocker and the sentence the board shows.
    Wait {
        /// What holds the item.
        blocker: WorkItemBlocker,
        /// The Vietnamese reason.
        reason: String,
    },
}

/// The wire name of a company role.
#[must_use]
pub fn role_name(role: CompanyRole) -> &'static str {
    match role {
        CompanyRole::Director => "director",
        CompanyRole::Advisor => "advisor",
        CompanyRole::Worker => "worker",
        CompanyRole::Qa => "qa",
        CompanyRole::Judge => "judge",
        CompanyRole::Chat => "chat",
    }
}

/// The company role a wire name names, or `None`.
#[must_use]
pub fn role_from_name(name: &str) -> Option<CompanyRole> {
    match name {
        "director" => Some(CompanyRole::Director),
        "advisor" => Some(CompanyRole::Advisor),
        "worker" => Some(CompanyRole::Worker),
        "qa" => Some(CompanyRole::Qa),
        "judge" => Some(CompanyRole::Judge),
        "chat" => Some(CompanyRole::Chat),
        _ => None,
    }
}

/// Lowercase path key: forward slashes, no trailing slash. Windows paths compare case-insensitively.
#[must_use]
pub fn checkout_key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// The workstream a squad session opens under: one per role and checkout.
#[must_use]
pub fn squad_workstream_key(role: CompanyRole, cwd: &str) -> String {
    format!("squad:{}:{}", role_name(role), checkout_key(cwd))
}

/// The role a squad workstream key names (`/^squad:([a-z]+):/`), or `None` for any other workstream.
#[must_use]
pub fn squad_workstream_role(workstream_id: &str) -> Option<CompanyRole> {
    let rest = workstream_id.strip_prefix("squad:")?;
    let (role, _) = rest.split_once(':')?;
    if role.is_empty() || !role.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return None;
    }
    role_from_name(role)
}

/// Whether a checkout is the repo itself or a folder inside it. `None` is never inside.
#[must_use]
pub fn is_inside_repo(checkout: Option<&str>, repo: &str) -> bool {
    let Some(checkout) = checkout else {
        return false;
    };
    let path = checkout_key(checkout);
    let root = checkout_key(repo);
    path == root || path.starts_with(&format!("{root}/"))
}

/// Whether two code areas overlap: the same area, or one is a folder of the other.
#[must_use]
pub fn areas_overlap(a: &str, b: &str) -> bool {
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

/// The last segment of a checkout path, as the board names it.
#[must_use]
pub fn checkout_name(checkout: &str) -> String {
    checkout
        .split(['\\', '/'])
        .rfind(|part| !part.is_empty())
        .unwrap_or(checkout)
        .to_owned()
}

fn blocker(kind: WorkItemBlockerKind) -> WorkItemBlocker {
    WorkItemBlocker {
        kind,
        sequence: None,
        area: None,
        running: None,
        limit: None,
        detail: None,
    }
}

fn wait_with(blocker: WorkItemBlocker) -> SchedulerDecision {
    let reason = blocker_reason(&blocker);
    SchedulerDecision::Wait { blocker, reason }
}

fn count(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn capacity_wait(running: i64, limit: i64) -> SchedulerDecision {
    wait_with(WorkItemBlocker {
        running: Some(running),
        limit: Some(limit),
        ..blocker(WorkItemBlockerKind::Capacity)
    })
}

fn at_parallel_cap(ctx: &SchedulerContext) -> bool {
    count(ctx.holds.len()) >= ctx.max_parallel
}

/// Decides one ready item. Callers check dependencies first; this only looks at agents and limits.
#[must_use]
pub fn decide_start(item: &SchedulerItem, ctx: &SchedulerContext) -> SchedulerDecision {
    let repo_key = checkout_key(&item.repo);
    let running_in_repo = count(
        ctx.holds
            .iter()
            .filter(|hold| checkout_key(&hold.repo) == repo_key)
            .count(),
    );
    if running_in_repo >= ctx.max_per_repo {
        let area = checkout_name(&item.repo);
        let reason = format!(
            "Repo {area} đang chạy {running_in_repo}/{} việc, chờ có chỗ trống.",
            ctx.max_per_repo
        );
        let blocker = WorkItemBlocker {
            running: Some(running_in_repo),
            limit: Some(ctx.max_per_repo),
            area: Some(area),
            ..blocker(WorkItemBlockerKind::RepoFull)
        };
        return SchedulerDecision::Wait { blocker, reason };
    }
    match item.kind {
        WorkItemAssigneeKind::Herdr | WorkItemAssigneeKind::Session => decide_named(item, ctx),
        _ if at_parallel_cap(ctx) => capacity_wait(count(ctx.holds.len()), ctx.max_parallel),
        WorkItemAssigneeKind::NewSession => decide_open(item, ctx),
        WorkItemAssigneeKind::Claude => decide_claude(item, ctx),
        WorkItemAssigneeKind::Agy => decide_agy(item, ctx),
        WorkItemAssigneeKind::Auto => decide_auto(item, ctx),
    }
}

fn decide_named(item: &SchedulerItem, ctx: &SchedulerContext) -> SchedulerDecision {
    let member = ctx
        .members
        .iter()
        .find(|entry| Some(&entry.key) == item.member_key.as_ref());
    let held = ctx
        .holds
        .iter()
        .any(|hold| Some(&hold.member_key) == item.member_key.as_ref());
    let Some(member) = member.filter(|member| member.free && !held) else {
        return wait_with(blocker(WorkItemBlockerKind::Agent));
    };
    if at_parallel_cap(ctx) {
        return capacity_wait(count(ctx.holds.len()), ctx.max_parallel);
    }
    if let Some(blocker) = conflict_with(item, member.cwd.as_deref(), ctx) {
        return wait_with(blocker);
    }
    SchedulerDecision::Use {
        member: member.clone(),
    }
}

fn decide_open(item: &SchedulerItem, ctx: &SchedulerContext) -> SchedulerDecision {
    // An editing item runs in its own worktree, so no checkout is shared; its areas still apply.
    if let Some(blocker) = conflict_with(item, None, ctx) {
        return wait_with(blocker);
    }
    SchedulerDecision::Open {
        cwd: item.repo.clone(),
        role: item.role.unwrap_or(CompanyRole::Chat),
        isolate: !item.read_only,
    }
}

fn decide_claude(item: &SchedulerItem, ctx: &SchedulerContext) -> SchedulerDecision {
    if ctx.claude_runs_open >= ctx.max_claude_runs {
        return capacity_wait(ctx.claude_runs_open, ctx.max_claude_runs);
    }
    let checkout = item.in_place.then_some(item.repo.as_str());
    if let Some(blocker) = conflict_with(item, checkout, ctx) {
        return wait_with(blocker);
    }
    SchedulerDecision::Claude {
        cwd: item.repo.clone(),
        read_only: item.read_only,
    }
}

fn decide_agy(item: &SchedulerItem, ctx: &SchedulerContext) -> SchedulerDecision {
    if ctx.agy_runs_open >= ctx.max_agy_runs {
        return capacity_wait(ctx.agy_runs_open, ctx.max_agy_runs);
    }
    let checkout = item.in_place.then_some(item.repo.as_str());
    if let Some(blocker) = conflict_with(item, checkout, ctx) {
        return wait_with(blocker);
    }
    SchedulerDecision::Agy {
        cwd: item.repo.clone(),
        read_only: item.read_only,
    }
}

fn fits_role(member: &SchedulerMember, role: Option<CompanyRole>) -> bool {
    role.is_none()
        || member.role.is_none()
        || member.role == role
        || member.role == Some(CompanyRole::Chat)
}

fn decide_auto(item: &SchedulerItem, ctx: &SchedulerContext) -> SchedulerDecision {
    let held = |key: &str| ctx.holds.iter().any(|hold| hold.member_key == key);
    // A subagent runs only in an omp session, where the dispatch asks for its task tool; a pane cannot.
    let subagent = item
        .agent
        .as_deref()
        .is_some_and(|agent| agent != DEFAULT_AGENT);
    let serving: Vec<&SchedulerMember> = ctx
        .members
        .iter()
        .filter(|member| {
            serves_repo(member, &item.repo)
                && (!subagent || member.assignee.kind == WorkItemAssigneeKind::Session)
        })
        .collect();
    let mut ordered: Vec<&SchedulerMember> = serving
        .iter()
        .copied()
        .filter(|member| member.free && !held(&member.key) && fits_role(member, item.role))
        .collect();
    ordered.sort_by(|a, b| {
        tier_of(a, item)
            .cmp(&tier_of(b, item))
            .then_with(|| locale_compare(&a.key, &b.key))
    });
    let mut blocked: Option<WorkItemBlocker> = None;
    for member in ordered {
        match conflict_with(item, member.cwd.as_deref(), ctx) {
            None => {
                return SchedulerDecision::Use {
                    member: member.clone(),
                };
            }
            Some(found) => {
                blocked.get_or_insert(found);
            }
        }
    }
    if let Some(blocker) = blocked {
        return wait_with(blocker);
    }
    if ctx.engine_worker == SquadSettingsEngineWorker::Claude
        && ctx.claude_runs_open < ctx.max_claude_runs
    {
        return decide_claude(item, ctx);
    }
    if ctx.engine_worker == SquadSettingsEngineWorker::Agy && ctx.agy_runs_open < ctx.max_agy_runs {
        return decide_agy(item, ctx);
    }
    let busy = serving
        .iter()
        .filter(|member| !member.free || held(&member.key))
        .count();
    open_or_refuse(item, ctx, busy)
}

/// Opens a new session when the squad's caps and free memory allow it. Otherwise it says why
/// nothing can take the item; busy agents in the repo are named too, but never block by themselves.
fn open_or_refuse(item: &SchedulerItem, ctx: &SchedulerContext, busy: usize) -> SchedulerDecision {
    let mut reasons: Vec<String> = Vec::new();
    if ctx.squad_sessions_open >= ctx.max_squad_sessions {
        reasons.push(format!(
            "đội đã mở {}/{} phiên",
            ctx.squad_sessions_open, ctx.max_squad_sessions
        ));
    }
    if ctx.free_bytes < ctx.min_free_bytes {
        reasons.push(format!(
            "RAM trống {} GB, cần {} GB",
            to_fixed(ctx.free_bytes / GIB, 1),
            to_fixed(ctx.min_free_bytes / GIB, 1)
        ));
    }
    if reasons.is_empty() {
        return decide_open(item, ctx);
    }
    if busy > 0 {
        reasons.insert(0, format!("{busy} phiên trong repo đang bận"));
    }
    SchedulerDecision::Wait {
        blocker: blocker(WorkItemBlockerKind::NoMember),
        reason: format!(
            "Chưa có agent trong repo {}, không mở thêm phiên được: {}.",
            checkout_name(&item.repo),
            reasons.join("; ")
        ),
    }
}

/// Whether a member serves a repo: it works inside the repo, or the squad opened it for the repo.
fn serves_repo(member: &SchedulerMember, repo: &str) -> bool {
    is_inside_repo(member.cwd.as_deref(), repo)
        || member
            .squad_repo
            .as_deref()
            .is_some_and(|squad_repo| checkout_key(squad_repo) == checkout_key(repo))
}

/// Lower tier is preferred: a role note naming the role, then the squad's own session, then the rest.
fn tier_of(member: &SchedulerMember, item: &SchedulerItem) -> u8 {
    if let (Some(role), Some(note)) = (item.role, member.note.as_deref())
        && note.to_lowercase().contains(role_name(role))
    {
        return 0;
    }
    let own_session = member
        .squad_repo
        .as_deref()
        .is_some_and(|squad_repo| checkout_key(squad_repo) == checkout_key(&item.repo));
    let role_fits =
        item.role.is_none() || member.role == item.role || member.role == Some(CompanyRole::Chat);
    if own_session && role_fits { 1 } else { 2 }
}

/// Why an editing item may not run in this checkout now, or `None`. Read-only items are never blocked.
fn conflict_with(
    item: &SchedulerItem,
    checkout: Option<&str>,
    ctx: &SchedulerContext,
) -> Option<WorkItemBlocker> {
    if item.read_only {
        return None;
    }
    let item_repo = checkout_key(&item.repo);
    for hold in ctx.holds.iter().filter(|hold| !hold.read_only) {
        if let (Some(mine), Some(theirs)) = (checkout, hold.checkout.as_deref())
            && checkout_key(mine) == checkout_key(theirs)
        {
            return Some(WorkItemBlocker {
                sequence: Some(hold.sequence),
                area: Some(checkout_name(mine)),
                ..blocker(WorkItemBlockerKind::Area)
            });
        }
        // Areas are paths inside a repo: the same path in another repo is another file.
        if checkout_key(&hold.repo) != item_repo {
            continue;
        }
        let area = item
            .areas
            .iter()
            .find(|mine| hold.areas.iter().any(|theirs| areas_overlap(mine, theirs)));
        if let Some(area) = area {
            return Some(WorkItemBlocker {
                sequence: Some(hold.sequence),
                area: Some(area.clone()),
                ..blocker(WorkItemBlockerKind::Area)
            });
        }
    }
    let checkout = checkout?;
    is_locked_by_busy_member(checkout, ctx).then(|| WorkItemBlocker {
        area: Some(checkout_name(checkout)),
        ..blocker(WorkItemBlockerKind::BusyCheckout)
    })
}

/// Whether a member busy in this checkout runs no work item the board holds.
fn is_locked_by_busy_member(checkout: &str, ctx: &SchedulerContext) -> bool {
    let key = checkout_key(checkout);
    ctx.members.iter().any(|member| {
        member.busy
            && member
                .cwd
                .as_deref()
                .is_some_and(|cwd| checkout_key(cwd) == key)
            && !ctx.holds.iter().any(|hold| hold.member_key == member.key)
    })
}
