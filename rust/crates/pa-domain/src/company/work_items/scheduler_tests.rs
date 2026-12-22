//! Ports `server/__tests__/workItemScheduler.test.ts`.

use pa_protocol::messages::{
    CompanyRole, SquadSettingsEngineWorker, WorkItemAssignee, WorkItemAssigneeKind,
    WorkItemBlocker, WorkItemBlockerKind,
};

use super::scheduler::{
    SchedulerContext, SchedulerDecision, SchedulerHold, SchedulerItem, SchedulerMember,
    areas_overlap, checkout_key, decide_start, is_inside_repo, squad_workstream_key,
    squad_workstream_role,
};
use super::settings::GIB;

const REPO: &str = "/work/folder/app";
const OTHER: &str = "/work/folder/other";

fn item() -> SchedulerItem {
    SchedulerItem {
        sequence: 1,
        kind: WorkItemAssigneeKind::Auto,
        member_key: None,
        repo: REPO.to_owned(),
        role: None,
        areas: vec![],
        read_only: false,
        in_place: false,
        agent: None,
    }
}

fn named(kind: WorkItemAssigneeKind, key: &str) -> SchedulerItem {
    SchedulerItem {
        kind,
        member_key: Some(key.to_owned()),
        ..item()
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

fn member(key: &str, assignee: WorkItemAssignee) -> SchedulerMember {
    SchedulerMember {
        key: key.to_owned(),
        assignee,
        cwd: Some(REPO.to_owned()),
        role: None,
        note: None,
        free: true,
        busy: false,
        squad_repo: None,
    }
}

fn herdr(pane_id: &str) -> SchedulerMember {
    member(
        &format!("herdr:{pane_id}"),
        WorkItemAssignee {
            kind: WorkItemAssigneeKind::Herdr,
            pane_id: Some(pane_id.to_owned()),
            session_id: None,
        },
    )
}

fn session(session_id: &str) -> SchedulerMember {
    member(
        &format!("session:{session_id}"),
        WorkItemAssignee {
            kind: WorkItemAssigneeKind::Session,
            pane_id: None,
            session_id: Some(session_id.to_owned()),
        },
    )
}

fn at_cwd(mut member: SchedulerMember, cwd: &str) -> SchedulerMember {
    member.cwd = Some(cwd.to_owned());
    member
}

fn busy(mut member: SchedulerMember) -> SchedulerMember {
    member.free = false;
    member.busy = true;
    member
}

fn not_free(mut member: SchedulerMember) -> SchedulerMember {
    member.free = false;
    member
}

fn squad(mut member: SchedulerMember, repo: &str, role: CompanyRole) -> SchedulerMember {
    member.squad_repo = Some(repo.to_owned());
    member.role = Some(role);
    member
}

fn hold(member_key: &str) -> SchedulerHold {
    SchedulerHold {
        member_key: member_key.to_owned(),
        sequence: 9,
        read_only: false,
        areas: vec![],
        repo: REPO.to_owned(),
        checkout: None,
    }
}

fn hold_areas(member_key: &str, sequence: i64, areas: &[&str]) -> SchedulerHold {
    SchedulerHold {
        sequence,
        areas: strings(areas),
        ..hold(member_key)
    }
}

fn hold_checkout(member_key: &str, sequence: i64, checkout: &str) -> SchedulerHold {
    SchedulerHold {
        sequence,
        checkout: Some(checkout.to_owned()),
        ..hold(member_key)
    }
}

fn ctx() -> SchedulerContext {
    SchedulerContext {
        members: vec![],
        holds: vec![],
        max_parallel: 4,
        max_per_repo: 8,
        max_squad_sessions: 3,
        squad_sessions_open: 0,
        free_bytes: 8.0 * GIB,
        min_free_bytes: 2.0 * GIB,
        claude_runs_open: 0,
        max_claude_runs: 2,
        agy_runs_open: 0,
        max_agy_runs: 2,
        engine_worker: SquadSettingsEngineWorker::Omp,
    }
}

fn with_members(members: Vec<SchedulerMember>) -> SchedulerContext {
    SchedulerContext { members, ..ctx() }
}

fn four_holds() -> Vec<SchedulerHold> {
    ["h1", "h2", "h3", "h4"]
        .iter()
        .map(|p| hold(&format!("herdr:{p}")))
        .collect()
}

fn used_key(decision: &SchedulerDecision) -> String {
    match decision {
        SchedulerDecision::Use { member } => member.key.clone(),
        other => panic!("expected use, got {other:?}"),
    }
}

fn blocker_of(decision: &SchedulerDecision) -> WorkItemBlocker {
    match decision {
        SchedulerDecision::Wait { blocker, .. } => blocker.clone(),
        other => panic!("expected wait, got {other:?}"),
    }
}

fn reason_of(decision: &SchedulerDecision) -> String {
    match decision {
        SchedulerDecision::Wait { reason, .. } => reason.clone(),
        other => panic!("expected wait, got {other:?}"),
    }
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

fn area_blocker(sequence: i64, area: &str) -> WorkItemBlocker {
    WorkItemBlocker {
        sequence: Some(sequence),
        area: Some(area.to_owned()),
        ..blocker(WorkItemBlockerKind::Area)
    }
}

fn capacity(running: i64, limit: i64) -> WorkItemBlocker {
    WorkItemBlocker {
        running: Some(running),
        limit: Some(limit),
        ..blocker(WorkItemBlockerKind::Capacity)
    }
}

fn open(role: CompanyRole, isolate: bool) -> SchedulerDecision {
    SchedulerDecision::Open {
        cwd: REPO.to_owned(),
        role,
        isolate,
    }
}

fn is_kind(decision: &SchedulerDecision, kind: &str) -> bool {
    let actual = match decision {
        SchedulerDecision::Use { .. } => "use",
        SchedulerDecision::Open { .. } => "open",
        SchedulerDecision::Claude { .. } => "claude",
        SchedulerDecision::Agy { .. } => "agy",
        SchedulerDecision::Wait { .. } => "wait",
    };
    actual == kind
}

// workItemScheduler.test.ts > decideStart: named herdr pane or session > uses the named member when it is free and nothing holds it
#[test]
fn named_uses_a_free_unheld_member() {
    let decision = decide_start(
        &named(WorkItemAssigneeKind::Herdr, "herdr:A"),
        &with_members(vec![herdr("A")]),
    );
    assert_eq!(used_key(&decision), "herdr:A");
}

// ... > waits on agent when the named member is absent
#[test]
fn named_waits_on_agent_when_absent() {
    let decision = decide_start(
        &named(WorkItemAssigneeKind::Session, "session:gone"),
        &ctx(),
    );
    assert_eq!(blocker_of(&decision), blocker(WorkItemBlockerKind::Agent));
}

// ... > waits on agent when the named member is not free
#[test]
fn named_waits_on_agent_when_not_free() {
    let decision = decide_start(
        &named(WorkItemAssigneeKind::Herdr, "herdr:A"),
        &with_members(vec![not_free(herdr("A"))]),
    );
    assert_eq!(blocker_of(&decision), blocker(WorkItemBlockerKind::Agent));
}

// ... > waits on agent when a running item already holds the member
#[test]
fn named_waits_on_agent_when_held() {
    let context = SchedulerContext {
        holds: vec![hold("herdr:A")],
        ..with_members(vec![herdr("A")])
    };
    let decision = decide_start(&named(WorkItemAssigneeKind::Herdr, "herdr:A"), &context);
    assert_eq!(blocker_of(&decision), blocker(WorkItemBlockerKind::Agent));
}

// ... > waits on capacity when running items reach maxParallel
#[test]
fn named_waits_on_capacity_at_max_parallel() {
    let context = SchedulerContext {
        holds: four_holds(),
        ..with_members(vec![herdr("A")])
    };
    let decision = decide_start(&named(WorkItemAssigneeKind::Herdr, "herdr:A"), &context);
    assert_eq!(blocker_of(&decision), capacity(4, 4));
    assert!(reason_of(&decision).contains("Đầy chỗ (4/4)"));
}

// ... > still uses the member one below the cap
#[test]
fn named_uses_the_member_one_below_the_cap() {
    let holds = ["h1", "h2", "h3"]
        .iter()
        .map(|p| hold(&format!("herdr:{p}")))
        .collect();
    let context = SchedulerContext {
        holds,
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(
        used_key(&decide_start(
            &named(WorkItemAssigneeKind::Herdr, "herdr:A"),
            &context
        )),
        "herdr:A"
    );
}

// ... > does not apply the RAM guard to a named member
#[test]
fn named_ignores_the_ram_guard() {
    let context = SchedulerContext {
        free_bytes: 0.0,
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(
        used_key(&decide_start(
            &named(WorkItemAssigneeKind::Herdr, "herdr:A"),
            &context
        )),
        "herdr:A"
    );
}

// ... > waits on area when a running item holds an overlapping area
#[test]
fn named_waits_on_an_overlapping_area() {
    let target = SchedulerItem {
        areas: strings(&["web/ui"]),
        ..named(WorkItemAssigneeKind::Herdr, "herdr:A")
    };
    let context = SchedulerContext {
        holds: vec![hold_areas("herdr:B", 5, &["web"])],
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(
        blocker_of(&decide_start(&target, &context)),
        area_blocker(5, "web/ui")
    );
}

// ... > does not hold an area named the same in another repo
#[test]
fn named_ignores_the_same_area_in_another_repo() {
    let target = SchedulerItem {
        areas: strings(&["readme.md"]),
        ..named(WorkItemAssigneeKind::Herdr, "herdr:A")
    };
    let other_repo = SchedulerHold {
        repo: "v:\\work\\folder\\other".to_owned(),
        ..hold_areas("herdr:B", 9, &["readme.md"])
    };
    let context = SchedulerContext {
        holds: vec![other_repo],
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(used_key(&decide_start(&target, &context)), "herdr:A");
}

// ... > treats a shared prefix as overlap only at a folder boundary
#[test]
fn named_treats_a_prefix_as_overlap_only_at_a_folder_boundary() {
    let target = SchedulerItem {
        areas: strings(&["api"]),
        ..named(WorkItemAssigneeKind::Herdr, "herdr:A")
    };
    let boundary = SchedulerContext {
        holds: vec![hold_areas("herdr:B", 9, &["api/v2"])],
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(
        blocker_of(&decide_start(&target, &boundary)),
        area_blocker(9, "api")
    );
    let partial = SchedulerContext {
        holds: vec![hold_areas("herdr:B", 9, &["apix"])],
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(used_key(&decide_start(&target, &partial)), "herdr:A");
}

// ... > waits on the checkout lock when another item edits the same checkout
#[test]
fn named_waits_on_the_checkout_lock() {
    let context = SchedulerContext {
        holds: vec![hold_checkout("herdr:B", 3, &format!("{REPO}/"))],
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(
        blocker_of(&decide_start(
            &named(WorkItemAssigneeKind::Herdr, "herdr:A"),
            &context
        )),
        area_blocker(3, "app")
    );
}

// ... > matches checkouts across Windows separators and case
#[test]
fn named_matches_checkouts_across_separators_and_case() {
    let context = SchedulerContext {
        holds: vec![hold_checkout("herdr:B", 3, "v:\\work\\folder\\app")],
        ..with_members(vec![at_cwd(herdr("A"), "V:/Work/Folder/App")])
    };
    let decision = decide_start(&named(WorkItemAssigneeKind::Herdr, "herdr:A"), &context);
    assert_eq!(blocker_of(&decision).kind, WorkItemBlockerKind::Area);
}

// ... > lets a read-only item take no area or checkout lock
#[test]
fn named_read_only_item_takes_no_lock() {
    let target = SchedulerItem {
        areas: strings(&["web"]),
        read_only: true,
        ..named(WorkItemAssigneeKind::Herdr, "herdr:A")
    };
    let holder = SchedulerHold {
        checkout: Some(REPO.to_owned()),
        ..hold_areas("herdr:B", 9, &["web"])
    };
    let context = SchedulerContext {
        holds: vec![holder],
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(used_key(&decide_start(&target, &context)), "herdr:A");
}

// ... > lets an editing item pass a read-only holder
#[test]
fn named_editing_item_passes_a_read_only_holder() {
    let target = SchedulerItem {
        areas: strings(&["web"]),
        ..named(WorkItemAssigneeKind::Herdr, "herdr:A")
    };
    let holder = SchedulerHold {
        read_only: true,
        checkout: Some(REPO.to_owned()),
        ..hold_areas("herdr:B", 9, &["web"])
    };
    let context = SchedulerContext {
        holds: vec![holder],
        ..with_members(vec![herdr("A")])
    };
    assert_eq!(used_key(&decide_start(&target, &context)), "herdr:A");
}

// ... > blocks a fifth item in a repo but lets an item in another repo start
#[test]
fn named_blocks_a_fifth_item_in_a_repo_but_not_in_another() {
    let holds: Vec<SchedulerHold> = (0..4).map(|i| hold(&format!("session:{i}"))).collect();
    let same_repo = decide_start(
        &item(),
        &SchedulerContext {
            holds: holds.clone(),
            max_per_repo: 4,
            ..ctx()
        },
    );
    assert_eq!(
        blocker_of(&same_repo),
        WorkItemBlocker {
            running: Some(4),
            limit: Some(4),
            area: Some("app".to_owned()),
            ..blocker(WorkItemBlockerKind::RepoFull)
        }
    );
    assert_eq!(
        reason_of(&same_repo),
        "Repo app đang chạy 4/4 việc, chờ có chỗ trống."
    );
    let other = at_cwd(session("other"), OTHER);
    let other_repo = decide_start(
        &SchedulerItem {
            repo: OTHER.to_owned(),
            ..item()
        },
        &SchedulerContext {
            holds,
            max_parallel: 12,
            max_per_repo: 4,
            members: vec![other],
            ..ctx()
        },
    );
    assert_eq!(used_key(&other_repo), "session:other");
}

// workItemScheduler.test.ts > decideStart: auto > picks an idle member inside the repo
#[test]
fn auto_picks_an_idle_member_inside_the_repo() {
    assert_eq!(
        used_key(&decide_start(&item(), &with_members(vec![session("a")]))),
        "session:a"
    );
}

// ... > never picks a member outside the repo, and opens nothing when the squad cap is zero
#[test]
fn auto_never_picks_outside_the_repo_and_opens_nothing_at_cap_zero() {
    let context = SchedulerContext {
        max_squad_sessions: 0,
        ..with_members(vec![at_cwd(session("a"), OTHER)])
    };
    let decision = decide_start(&item(), &context);
    assert_eq!(
        blocker_of(&decision),
        blocker(WorkItemBlockerKind::NoMember)
    );
    assert!(reason_of(&decision).contains("Chưa có agent trong repo app"));
}

// ... > breaks ties by member key
#[test]
fn auto_breaks_ties_by_member_key() {
    assert_eq!(
        used_key(&decide_start(
            &item(),
            &with_members(vec![session("b"), session("a")])
        )),
        "session:a"
    );
}

// ... > prefers the squad-opened session with the same repo and role
#[test]
fn auto_prefers_the_squad_session_with_the_same_repo_and_role() {
    let target = SchedulerItem {
        role: Some(CompanyRole::Qa),
        ..item()
    };
    let context = with_members(vec![herdr("A"), squad(session("S"), REPO, CompanyRole::Qa)]);
    assert_eq!(used_key(&decide_start(&target, &context)), "session:S");
}

// ... > prefers a role note naming the role over squad reuse
#[test]
fn auto_prefers_a_role_note_over_squad_reuse() {
    let target = SchedulerItem {
        role: Some(CompanyRole::Qa),
        ..item()
    };
    let mut noted = herdr("A");
    noted.note = Some("Chuyên QA mobile".to_owned());
    let context = with_members(vec![squad(session("S"), REPO, CompanyRole::Qa), noted]);
    assert_eq!(used_key(&decide_start(&target, &context)), "herdr:A");
}

// ... > gives squad reuse only to a session the squad opened for this repo
#[test]
fn auto_gives_squad_reuse_only_to_this_repo() {
    let target = SchedulerItem {
        role: Some(CompanyRole::Qa),
        ..item()
    };
    let context = with_members(vec![
        squad(session("A"), OTHER, CompanyRole::Qa),
        squad(session("B"), REPO, CompanyRole::Qa),
    ]);
    assert_eq!(used_key(&decide_start(&target, &context)), "session:B");
}

// ... > reaches a squad worktree outside the repo folder when the squad opened it for the repo
#[test]
fn auto_reaches_a_squad_worktree_outside_the_repo() {
    let target = SchedulerItem {
        role: Some(CompanyRole::Qa),
        ..item()
    };
    let worktree = squad(
        at_cwd(session("W"), "/work/folder/.worktrees/squad-1a2b3c4d"),
        REPO,
        CompanyRole::Qa,
    );
    assert_eq!(
        used_key(&decide_start(&target, &with_members(vec![worktree]))),
        "session:W"
    );
}

// ... > never picks a herdr pane for a subagent, and opens a read-only omp session in the repo for it
#[test]
fn auto_never_picks_a_pane_for_a_subagent() {
    let target = SchedulerItem {
        agent: Some("scout".to_owned()),
        read_only: true,
        ..item()
    };
    assert_eq!(
        decide_start(&target, &with_members(vec![herdr("A")])),
        open(CompanyRole::Chat, false)
    );
}

// ... > gives a subagent a free omp session in the repo, never a herdr pane
#[test]
fn auto_gives_a_subagent_a_free_session() {
    let target = SchedulerItem {
        agent: Some("reviewer".to_owned()),
        ..item()
    };
    assert_eq!(
        used_key(&decide_start(
            &target,
            &with_members(vec![herdr("A"), session("S")])
        )),
        "session:S"
    );
}

// ... > leaves busy herdr panes out of the refusal for a subagent, since none can take it
#[test]
fn auto_leaves_busy_panes_out_of_a_subagent_refusal() {
    let target = SchedulerItem {
        agent: Some("reviewer".to_owned()),
        ..item()
    };
    let context = SchedulerContext {
        max_squad_sessions: 0,
        ..with_members(vec![busy(herdr("A"))])
    };
    let decision = decide_start(&target, &context);
    assert_eq!(
        blocker_of(&decision),
        blocker(WorkItemBlockerKind::NoMember)
    );
    assert!(!reason_of(&decision).contains("bận"));
}

// ... > still lets the default worker take a free herdr pane
#[test]
fn auto_lets_the_default_worker_take_a_pane() {
    let task = SchedulerItem {
        agent: Some("task".to_owned()),
        ..item()
    };
    assert_eq!(
        used_key(&decide_start(&task, &with_members(vec![herdr("A")]))),
        "herdr:A"
    );
    assert_eq!(
        used_key(&decide_start(&item(), &with_members(vec![herdr("A")]))),
        "herdr:A"
    );
}

// ... > keeps an explicit herdr assignee open to a subagent
#[test]
fn auto_keeps_an_explicit_pane_open_to_a_subagent() {
    let target = SchedulerItem {
        agent: Some("scout".to_owned()),
        read_only: true,
        ..named(WorkItemAssigneeKind::Herdr, "herdr:A")
    };
    assert_eq!(
        used_key(&decide_start(&target, &with_members(vec![herdr("A")]))),
        "herdr:A"
    );
}

// ... > skips a busy member and opens a session instead
#[test]
fn auto_skips_a_busy_member_and_opens() {
    assert_eq!(
        decide_start(&item(), &with_members(vec![not_free(session("a"))])),
        open(CompanyRole::Chat, true)
    );
}

// ... > skips a member that a running item holds
#[test]
fn auto_skips_a_held_member() {
    let context = SchedulerContext {
        holds: vec![hold("session:a")],
        ..with_members(vec![session("a")])
    };
    assert!(is_kind(&decide_start(&item(), &context), "open"));
}

// ... > moves past a member whose checkout is locked to the next idle member
#[test]
fn auto_moves_past_a_locked_checkout() {
    let context = SchedulerContext {
        holds: vec![hold_checkout("herdr:H", 3, REPO)],
        ..with_members(vec![
            session("a"),
            at_cwd(session("b"), &format!("{REPO}/sub")),
        ])
    };
    assert_eq!(used_key(&decide_start(&item(), &context)), "session:b");
}

// ... > waits on the area of the first conflict when every idle member is locked
#[test]
fn auto_waits_on_the_first_conflict_when_all_are_locked() {
    let context = SchedulerContext {
        holds: vec![hold_checkout("herdr:H", 3, REPO)],
        ..with_members(vec![session("a")])
    };
    assert_eq!(
        blocker_of(&decide_start(&item(), &context)),
        area_blocker(3, "app")
    );
}

// ... > waits on capacity before looking at members
#[test]
fn auto_waits_on_capacity_first() {
    let context = SchedulerContext {
        holds: four_holds(),
        ..with_members(vec![session("a")])
    };
    assert_eq!(blocker_of(&decide_start(&item(), &context)), capacity(4, 4));
}

// ... > opens a chat session in the repo when nothing is idle
#[test]
fn auto_opens_a_chat_session_when_nothing_is_idle() {
    assert_eq!(decide_start(&item(), &ctx()), open(CompanyRole::Chat, true));
}

// ... > opens a session with the item role when it has one
#[test]
fn auto_opens_with_the_item_role() {
    let target = SchedulerItem {
        role: Some(CompanyRole::Qa),
        ..item()
    };
    assert_eq!(decide_start(&target, &ctx()), open(CompanyRole::Qa, true));
}

// ... > refuses to open when free memory is below the threshold
#[test]
fn auto_refuses_to_open_below_the_ram_threshold() {
    let decision = decide_start(
        &item(),
        &SchedulerContext {
            free_bytes: GIB,
            ..ctx()
        },
    );
    assert_eq!(
        blocker_of(&decision),
        blocker(WorkItemBlockerKind::NoMember)
    );
    assert!(reason_of(&decision).contains("RAM trống 1.0 GB, cần 2.0 GB"));
}

// ... > refuses to open when the squad has reached its session cap
#[test]
fn auto_refuses_to_open_at_the_session_cap() {
    let decision = decide_start(
        &item(),
        &SchedulerContext {
            squad_sessions_open: 3,
            max_squad_sessions: 3,
            ..ctx()
        },
    );
    assert_eq!(
        blocker_of(&decision),
        blocker(WorkItemBlockerKind::NoMember)
    );
    assert!(reason_of(&decision).contains("đội đã mở 3/3 phiên"));
}

// ... > names busy agents in the repo in the refusal, without blocking on them alone
#[test]
fn auto_names_busy_agents_in_the_refusal() {
    let context = SchedulerContext {
        max_squad_sessions: 0,
        ..with_members(vec![not_free(session("a"))])
    };
    let decision = decide_start(&item(), &context);
    assert_eq!(
        blocker_of(&decision),
        blocker(WorkItemBlockerKind::NoMember)
    );
    assert!(reason_of(&decision).contains("1 phiên trong repo đang bận"));
    assert!(reason_of(&decision).contains("đội đã mở 0/0 phiên"));
}

fn new_session() -> SchedulerItem {
    SchedulerItem {
        kind: WorkItemAssigneeKind::NewSession,
        ..item()
    }
}

// workItemScheduler.test.ts > decideStart: new session > opens in the repo with the item role, or chat when it has none
#[test]
fn new_session_opens_with_the_role_or_chat() {
    let worker = SchedulerItem {
        role: Some(CompanyRole::Worker),
        ..new_session()
    };
    assert_eq!(
        decide_start(&worker, &ctx()),
        open(CompanyRole::Worker, true)
    );
    assert_eq!(
        decide_start(&new_session(), &ctx()),
        open(CompanyRole::Chat, true)
    );
}

// ... > is not held back by free memory or the squad session cap
#[test]
fn new_session_ignores_memory_and_the_session_cap() {
    let context = SchedulerContext {
        free_bytes: 0.0,
        squad_sessions_open: 9,
        max_squad_sessions: 0,
        ..ctx()
    };
    assert!(is_kind(&decide_start(&new_session(), &context), "open"));
}

// ... > still waits on capacity
#[test]
fn new_session_still_waits_on_capacity() {
    let context = SchedulerContext {
        holds: four_holds(),
        ..ctx()
    };
    assert_eq!(
        blocker_of(&decide_start(&new_session(), &context)),
        capacity(4, 4)
    );
}

// ... > opens an isolated session even when another item holds the repo checkout
#[test]
fn new_session_opens_isolated_despite_a_held_checkout() {
    let context = SchedulerContext {
        holds: vec![hold_checkout("herdr:H", 3, REPO)],
        ..ctx()
    };
    assert_eq!(
        decide_start(&new_session(), &context),
        open(CompanyRole::Chat, true)
    );
}

// ... > still waits on the area of a running item the new session would overlap
#[test]
fn new_session_waits_on_an_overlapping_area() {
    let target = SchedulerItem {
        areas: strings(&["app/ui"]),
        ..new_session()
    };
    let context = SchedulerContext {
        holds: vec![hold_areas("herdr:H", 3, &["app"])],
        ..ctx()
    };
    assert_eq!(
        blocker_of(&decide_start(&target, &context)),
        area_blocker(3, "app/ui")
    );
}

// ... > opens the repo itself, without isolation, for a read-only new session
#[test]
fn new_session_read_only_opens_the_repo_itself() {
    let target = SchedulerItem {
        read_only: true,
        ..new_session()
    };
    let context = SchedulerContext {
        holds: vec![hold_checkout("herdr:H", 3, REPO)],
        ..ctx()
    };
    assert_eq!(
        decide_start(&target, &context),
        open(CompanyRole::Chat, false)
    );
}

// workItemScheduler.test.ts > decideStart: busy agents and isolation > waits on the checkout of a busy agent outside the board for an editing auto item
#[test]
fn busy_agent_locks_its_checkout_for_an_editing_auto_item() {
    let decision = decide_start(
        &item(),
        &with_members(vec![session("a"), busy(session("b"))]),
    );
    assert_eq!(
        blocker_of(&decision),
        WorkItemBlocker {
            area: Some("app".to_owned()),
            ..blocker(WorkItemBlockerKind::BusyCheckout)
        }
    );
    assert!(reason_of(&decision).contains("đang làm trong app"));
}

// ... > lets a read-only item use an idle member while a busy agent shares its checkout
#[test]
fn busy_agent_does_not_block_a_read_only_item() {
    let target = SchedulerItem {
        read_only: true,
        ..item()
    };
    assert_eq!(
        used_key(&decide_start(
            &target,
            &with_members(vec![session("a"), busy(session("b"))])
        )),
        "session:a"
    );
}

// ... > ignores a busy agent whose work the board holds read-only
#[test]
fn busy_agent_held_read_only_is_ignored() {
    let read_only = SchedulerHold {
        read_only: true,
        checkout: Some(REPO.to_owned()),
        ..hold("session:b")
    };
    let context = SchedulerContext {
        holds: vec![read_only],
        ..with_members(vec![session("a"), busy(session("b"))])
    };
    assert_eq!(used_key(&decide_start(&item(), &context)), "session:a");
}

// ... > makes an explicit editing item wait while a busy agent works in its checkout
#[test]
fn busy_agent_blocks_an_explicit_editing_item() {
    let decision = decide_start(
        &named(WorkItemAssigneeKind::Herdr, "herdr:A"),
        &with_members(vec![herdr("A"), busy(session("b"))]),
    );
    assert_eq!(
        blocker_of(&decision),
        WorkItemBlocker {
            area: Some("app".to_owned()),
            ..blocker(WorkItemBlockerKind::BusyCheckout)
        }
    );
}

// ... > opens an isolated session for an editing item when a busy agent shares the repo
#[test]
fn busy_agent_in_the_repo_leads_to_an_isolated_session() {
    assert_eq!(
        decide_start(&item(), &with_members(vec![busy(session("b"))])),
        open(CompanyRole::Chat, true)
    );
}

// ... > does not lock a checkout for a busy agent outside the repo
#[test]
fn busy_agent_outside_the_repo_locks_nothing() {
    let context = with_members(vec![session("a"), busy(at_cwd(session("b"), OTHER))]);
    assert_eq!(used_key(&decide_start(&item(), &context)), "session:a");
}

// workItemScheduler.test.ts > scheduler helpers > normalizes checkout keys across separators, case, and trailing slashes
#[test]
fn helpers_normalize_checkout_keys() {
    assert_eq!(checkout_key("V:\\Work\\App\\"), "v:/work/app");
}

// ... > treats an area and its sub-area as overlapping, but not a longer name that shares characters
#[test]
fn helpers_overlap_areas_at_folder_boundaries() {
    assert!(areas_overlap("web", "web"));
    assert!(areas_overlap("web", "web/ui"));
    assert!(!areas_overlap("web", "webapp"));
}

// ... > finds a checkout inside the repo, and never an undefined one
#[test]
fn helpers_find_a_checkout_inside_the_repo() {
    assert!(is_inside_repo(Some(REPO), REPO));
    assert!(is_inside_repo(Some(&format!("{REPO}/sub")), REPO));
    assert!(!is_inside_repo(Some("/work/folder/application"), REPO));
    assert!(!is_inside_repo(None, REPO));
}

// Extra (no Node test): the squad workstream key and the role it names.
#[test]
fn helpers_key_squad_workstreams_and_read_their_role() {
    assert_eq!(
        squad_workstream_key(CompanyRole::Qa, "V:\\Work\\App\\"),
        "squad:qa:v:/work/app"
    );
    assert_eq!(
        squad_workstream_role("squad:qa:v:/work/app"),
        Some(CompanyRole::Qa)
    );
    assert_eq!(squad_workstream_role("squad:boss:x"), None);
    assert_eq!(squad_workstream_role("other:qa:x"), None);
}

fn claude() -> SchedulerItem {
    SchedulerItem {
        kind: WorkItemAssigneeKind::Claude,
        ..item()
    }
}

// workItemScheduler.test.ts > decideStart: Claude Code runs > starts an editing run in the item repo; the service isolates its checkout
#[test]
fn claude_starts_an_editing_run_in_the_repo() {
    assert_eq!(
        decide_start(&claude(), &ctx()),
        SchedulerDecision::Claude {
            cwd: REPO.to_owned(),
            read_only: false
        }
    );
}

// ... > starts a read-only run in the repo itself
#[test]
fn claude_starts_a_read_only_run_in_the_repo() {
    let target = SchedulerItem {
        read_only: true,
        ..claude()
    };
    assert_eq!(
        decide_start(&target, &ctx()),
        SchedulerDecision::Claude {
            cwd: REPO.to_owned(),
            read_only: true
        }
    );
}

// ... > waits once the claude run cap is full
#[test]
fn claude_waits_at_the_run_cap() {
    let decision = decide_start(
        &claude(),
        &SchedulerContext {
            claude_runs_open: 2,
            max_claude_runs: 2,
            ..ctx()
        },
    );
    assert_eq!(blocker_of(&decision).kind, WorkItemBlockerKind::Capacity);
}

// ... > counts claude runs against the folder cap as well
#[test]
fn claude_counts_against_the_folder_cap() {
    let decision = decide_start(
        &claude(),
        &SchedulerContext {
            max_parallel: 1,
            holds: vec![hold("herdr:p1")],
            ..ctx()
        },
    );
    assert!(is_kind(&decision, "wait"));
}

// ... > waits behind an editing run that shares an area
#[test]
fn claude_waits_behind_a_shared_area() {
    let target = SchedulerItem {
        areas: strings(&["web"]),
        ..claude()
    };
    let decision = decide_start(
        &target,
        &SchedulerContext {
            holds: vec![hold_areas("claude", 2, &["web"])],
            ..ctx()
        },
    );
    assert!(is_kind(&decision, "wait"));
}

// ... > prefers an idle member over a CLI run for an auto item
#[test]
fn claude_auto_prefers_an_idle_member() {
    let context = SchedulerContext {
        engine_worker: SquadSettingsEngineWorker::Claude,
        ..with_members(vec![herdr("p1")])
    };
    assert_eq!(used_key(&decide_start(&item(), &context)), "herdr:p1");
}

// ... > starts a claude run for an auto item when Claude is selected and a slot is free
#[test]
fn claude_auto_starts_a_run_when_selected() {
    let context = SchedulerContext {
        engine_worker: SquadSettingsEngineWorker::Claude,
        ..ctx()
    };
    assert_eq!(
        decide_start(&item(), &context),
        SchedulerDecision::Claude {
            cwd: REPO.to_owned(),
            read_only: false
        }
    );
}

// ... > leaves an auto item to omp when the Claude cap is full
#[test]
fn claude_auto_falls_back_to_omp_at_the_cap() {
    let context = SchedulerContext {
        engine_worker: SquadSettingsEngineWorker::Claude,
        claude_runs_open: 2,
        max_claude_runs: 2,
        ..ctx()
    };
    assert!(is_kind(&decide_start(&item(), &context), "open"));
}

// ... > keeps an auto item on omp when the worker engine is omp
#[test]
fn claude_auto_stays_on_omp_for_the_omp_engine() {
    assert!(is_kind(&decide_start(&item(), &ctx()), "open"));
}

// ... > starts an agy run for an auto item when its slot is free
#[test]
fn agy_auto_starts_a_run_when_free() {
    let context = SchedulerContext {
        engine_worker: SquadSettingsEngineWorker::Agy,
        ..ctx()
    };
    assert_eq!(
        decide_start(&item(), &context),
        SchedulerDecision::Agy {
            cwd: REPO.to_owned(),
            read_only: false
        }
    );
}

// ... > leaves an auto item to omp when the agy cap is full
#[test]
fn agy_auto_falls_back_to_omp_at_the_cap() {
    let context = SchedulerContext {
        engine_worker: SquadSettingsEngineWorker::Agy,
        agy_runs_open: 2,
        max_agy_runs: 2,
        ..ctx()
    };
    assert!(is_kind(&decide_start(&item(), &context), "open"));
}

// ... > waits when an agy auto run conflicts with an editing item
#[test]
fn agy_auto_waits_on_a_conflicting_area() {
    let target = SchedulerItem {
        areas: strings(&["web/ui"]),
        ..item()
    };
    let context = SchedulerContext {
        engine_worker: SquadSettingsEngineWorker::Agy,
        holds: vec![hold_areas("agy", 2, &["web"])],
        ..ctx()
    };
    let decision = decide_start(&target, &context);
    assert_eq!(blocker_of(&decision), area_blocker(2, "web/ui"));
}
