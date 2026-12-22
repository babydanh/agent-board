use std::sync::atomic::{AtomicUsize, Ordering};

use pa_protocol::messages::QuestionKind;

use super::*;

const T0: i64 = 1_767_225_600_000; // Date.parse('2026-01-01T00:00:00.000Z')
const IDLE_MS: i64 = DEFAULT_POOL_LIMITS.idle_park_seconds * 1000;
const MODEL: &str = "openai-codex/gpt-6-luna:xhigh";

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn uuid() -> String {
    format!(
        "00000000-0000-4000-8000-{:012}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// `new Date(T0 + offset).toISOString()` for an offset within one day of T0.
fn at(offset_ms: i64) -> String {
    let (day, in_day) = if offset_ms < 0 {
        ("2025-12-31", 86_400_000 + offset_ms)
    } else {
        ("2026-01-01", offset_ms)
    };
    format!(
        "{day}T{:02}:{:02}:{:02}.{:03}Z",
        in_day / 3_600_000,
        in_day / 60_000 % 60,
        in_day / 1000 % 60,
        in_day % 1000
    )
}

fn session(status: CompanySessionStatus) -> CompanySession {
    CompanySession {
        id: uuid(),
        code: "PA-S0001".to_owned(),
        name: "worker alpha".to_owned(),
        role: CompanyRole::Worker,
        workstream_id: uuid(),
        workspace_key: "ws".to_owned(),
        cwd: None,
        requested_model: MODEL.to_owned(),
        effective_model: None,
        native_session_id: None,
        native_session_path: None,
        agent_id: None,
        run_epoch: 3,
        status,
        active_task_id: None,
        last_used_at: at(0),
        context_snapshot: None,
        handoff_artifact_id: None,
        insight: None,
    }
}

fn coded(code: &str, status: CompanySessionStatus, last_used_offset: i64) -> CompanySession {
    CompanySession {
        code: code.to_owned(),
        last_used_at: at(last_used_offset),
        ..session(status)
    }
}

fn question(session_id: &str) -> Question {
    Question {
        id: uuid(),
        session_id: session_id.to_owned(),
        task_id: None,
        run_epoch: 1,
        native_tool_call_id: None,
        kind: QuestionKind::Approval,
        title: "Approve the lockfile update?".to_owned(),
        questions: Vec::new(),
        action_digest: None,
        status: QuestionStatus::Pending,
        answer: None,
        created_at: at(0),
        resolved_at: None,
    }
}

fn pool_with(max_retained_sessions: usize, max_live_runners: usize) -> SessionPool {
    SessionPool::new(PoolLimits {
        max_retained_sessions,
        max_live_runners,
        ..DEFAULT_POOL_LIMITS
    })
}

/// A pool holding `count` idle worker sessions, oldest first.
fn pool_with_idle(count: usize) -> (SessionPool, Vec<CompanySession>) {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let sessions: Vec<CompanySession> = (0..count)
        .map(|index| {
            let offset = i64::try_from(index).unwrap() * 1000;
            coded(
                &format!("PA-S{:04}", index + 1),
                CompanySessionStatus::Idle,
                offset,
            )
        })
        .collect();
    for entry in &sessions {
        pool.upsert(entry.clone());
    }
    (pool, sessions)
}

fn request(role: CompanyRole, workstream_id: &str, model: &str) -> SessionRequest {
    SessionRequest {
        role,
        workstream_id: workstream_id.to_owned(),
        requested_model: model.to_owned(),
        prefer_session_id: None,
        pinned_session_ids: Vec::new(),
        require_live_runner: None,
    }
}

fn fresh_worker() -> SessionRequest {
    request(CompanyRole::Worker, &uuid(), MODEL)
}

fn queue_of(decision: &AllocationDecision) -> (PoolQueueCode, Vec<String>) {
    match decision {
        AllocationDecision::Queue {
            code, blocked_by, ..
        } => (*code, blocked_by.clone()),
        other => panic!("expected a queue decision, got {other:?}"),
    }
}

// Node: "allocates while the pool is below the retained limit"
#[test]
fn allocates_while_the_pool_is_below_the_retained_limit() {
    let (pool, _) = pool_with_idle(3);
    assert!(matches!(
        pool.plan(&fresh_worker()),
        AllocationDecision::Allocate { .. }
    ));
}

// Node: "reuses an idle session of the same workstream without restarting it"
#[test]
fn reuses_an_idle_session_of_the_same_workstream_without_restarting_it() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let idle = CompanySession {
        run_epoch: 4,
        ..session(CompanySessionStatus::Idle)
    };
    pool.upsert(idle.clone());
    let decision = pool.plan(&request(CompanyRole::Worker, &idle.workstream_id, MODEL));
    let AllocationDecision::Reuse {
        session,
        run_epoch,
        reason,
    } = decision
    else {
        panic!("expected reuse, got {decision:?}");
    };
    assert_eq!((run_epoch, session.status), (4, CompanySessionStatus::Idle));
    assert_eq!(
        reason,
        "Reuse idle PA-S0001: same workstream, role and model."
    );
}

// Node: "bumps the epoch when it reopens a parked session on its own native history"
#[test]
fn bumps_the_epoch_when_it_reopens_a_parked_session() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let parked = CompanySession {
        run_epoch: 7,
        native_session_id: Some("native-7".to_owned()),
        ..session(CompanySessionStatus::Parked)
    };
    pool.upsert(parked.clone());
    let decision = pool.plan(&request(CompanyRole::Worker, &parked.workstream_id, MODEL));
    let AllocationDecision::Reuse {
        session,
        run_epoch,
        reason,
    } = decision
    else {
        panic!("expected reuse, got {decision:?}");
    };
    assert_eq!(run_epoch, 8);
    assert_eq!(session.native_session_id.as_deref(), Some("native-7"));
    assert_eq!(
        reason,
        "Reopen PA-S0001: same workstream and role, history preserved."
    );
}

// Node: "never hijacks a session that is busy or waiting on the user"
#[test]
fn never_hijacks_a_session_that_is_busy_or_waiting_on_the_user() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let workstream = uuid();
    for status in [
        CompanySessionStatus::Busy,
        CompanySessionStatus::WaitingInput,
    ] {
        pool.upsert(CompanySession {
            workstream_id: workstream.clone(),
            ..session(status)
        });
    }
    assert!(matches!(
        pool.plan(&request(CompanyRole::Worker, &workstream, MODEL)),
        AllocationDecision::Allocate { .. }
    ));
}

#[test]
fn prefers_an_idle_session_then_the_router_target_over_a_parked_one() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let workstream = uuid();
    let parked = CompanySession {
        workstream_id: workstream.clone(),
        ..coded("PA-S0001", CompanySessionStatus::Parked, 5000)
    };
    let idle = CompanySession {
        workstream_id: workstream.clone(),
        ..coded("PA-S0002", CompanySessionStatus::Idle, 0)
    };
    pool.upsert(parked.clone());
    pool.upsert(idle.clone());
    let mut wanted = request(CompanyRole::Worker, &workstream, MODEL);
    let AllocationDecision::Reuse { session, .. } = pool.plan(&wanted) else {
        panic!()
    };
    assert_eq!(session.id, idle.id);
    wanted.prefer_session_id = Some(parked.id.clone());
    let AllocationDecision::Reuse { session, .. } = pool.plan(&wanted) else {
        panic!()
    };
    assert_eq!(session.id, parked.id);
    // Another model is not a fallback.
    assert!(matches!(
        pool.plan(&request(CompanyRole::Worker, &workstream, "other/model")),
        AllocationDecision::Allocate { .. }
    ));
}

// Node: "offers the oldest parked session when the pool is full"
#[test]
fn offers_the_oldest_parked_session_when_the_pool_is_full() {
    let (mut pool, sessions) = pool_with_idle(10);
    for entry in &sessions {
        pool.upsert(CompanySession {
            status: CompanySessionStatus::Parked,
            ..entry.clone()
        });
    }
    let AllocationDecision::Allocate {
        archive_candidates,
        run_epoch,
        reason,
        mint,
    } = pool.plan(&fresh_worker())
    else {
        panic!("expected allocate");
    };
    assert_eq!(archive_candidates[0].id, sessions[0].id);
    assert_eq!(archive_candidates.len(), 10);
    assert_eq!(run_epoch, 1);
    assert_eq!(mint.status, CompanySessionStatus::Starting);
    assert_eq!(
        reason,
        "Archive PA-S0001 (parked, no task, no pending question) to free a retained slot."
    );
}

// Node: "reports the runner limit before suggesting an archive that would not help"
#[test]
fn reports_the_runner_limit_before_suggesting_an_archive() {
    let mut pool = pool_with(2, 1);
    let live = coded("PA-S0001", CompanySessionStatus::Busy, 0);
    pool.upsert(live.clone());
    pool.upsert(coded("PA-S0002", CompanySessionStatus::Parked, 0));
    assert_eq!(
        queue_of(&pool.plan(&fresh_worker())),
        (PoolQueueCode::LiveLimit, vec![live.id])
    );
}

// Node: "allocates after the live-runner limit is raised"
#[test]
fn allocates_after_the_live_runner_limit_is_raised() {
    let mut pool = pool_with(8, 1);
    pool.upsert(session(CompanySessionStatus::Busy));
    let wanted = fresh_worker();
    assert_eq!(queue_of(&pool.plan(&wanted)).0, PoolQueueCode::LiveLimit);
    pool.set_live_runner_limits(2, 10);
    assert!(matches!(
        pool.plan(&wanted),
        AllocationDecision::Allocate { .. }
    ));
}

// Node: "refuses to evict a session that is live, running, or awaiting input"
#[test]
fn refuses_to_evict_a_session_that_is_live_running_or_awaiting_input() {
    let mut pool = pool_with(2, 8);
    let busy = session(CompanySessionStatus::Busy);
    let waiting = CompanySession {
        active_task_id: Some(uuid()),
        ..session(CompanySessionStatus::WaitingInput)
    };
    pool.upsert(busy.clone());
    pool.upsert(waiting.clone());
    assert_eq!(
        queue_of(&pool.plan(&fresh_worker())),
        (PoolQueueCode::PoolFull, vec![busy.id, waiting.id])
    );
}

// Node: "refuses to evict a pinned parked session"
#[test]
fn refuses_to_evict_a_pinned_parked_session() {
    let mut pool = pool_with(1, 8);
    let pinned = session(CompanySessionStatus::Parked);
    pool.upsert(pinned.clone());
    pool.pin(&pinned.id);
    assert_eq!(
        queue_of(&pool.plan(&fresh_worker())).0,
        PoolQueueCode::PoolFull
    );
    // A pin carried by the request counts the same way.
    pool.unpin(&pinned.id);
    let mut wanted = fresh_worker();
    wanted.pinned_session_ids = vec![pinned.id.clone()];
    assert_eq!(queue_of(&pool.plan(&wanted)).0, PoolQueueCode::PoolFull);
    assert!(matches!(
        pool.plan(&fresh_worker()),
        AllocationDecision::Allocate { .. }
    ));
}

// Node: "never archives a parked session before its handoff is stored"
#[test]
fn never_archives_a_parked_session_before_its_handoff_is_stored() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let parked = session(CompanySessionStatus::Parked);
    pool.upsert(parked.clone());
    assert_eq!(
        pool.plan_archive(&parked.id, &[], false),
        ArchiveDecision::Refuse(ArchiveRefusal::HandoffNotStored)
    );
    assert_eq!(
        pool.plan_archive(&parked.id, &[], true),
        ArchiveDecision::Archive
    );
}

// Node: "keeps a parked session that still has a pending question"
#[test]
fn keeps_a_parked_session_that_still_has_a_pending_question() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let parked = session(CompanySessionStatus::Parked);
    pool.upsert(parked.clone());
    assert_eq!(
        pool.plan_archive(&parked.id, &[question(&parked.id)], true),
        ArchiveDecision::Refuse(ArchiveRefusal::PendingQuestion)
    );
    let answered = Question {
        status: QuestionStatus::Answered,
        ..question(&parked.id)
    };
    assert_eq!(
        pool.plan_archive(&parked.id, &[answered], true),
        ArchiveDecision::Archive
    );
}

#[test]
fn archive_refusals_check_status_task_and_pin_before_the_handoff() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let idle = session(CompanySessionStatus::Idle);
    let tasked = CompanySession {
        active_task_id: Some(uuid()),
        ..session(CompanySessionStatus::Parked)
    };
    let pinned = session(CompanySessionStatus::Parked);
    for entry in [&idle, &tasked, &pinned] {
        pool.upsert(entry.clone());
    }
    pool.pin(&pinned.id);
    let refusal = |id: &str| match pool.plan_archive(id, &[], false) {
        ArchiveDecision::Refuse(reason) => reason.as_str(),
        ArchiveDecision::Archive => "archive",
    };
    assert_eq!(
        [
            refusal("missing"),
            refusal(&idle.id),
            refusal(&tasked.id),
            refusal(&pinned.id)
        ],
        ["unknown_session", "not_parked", "has_active_task", "pinned"]
    );
}

// Node: "frees the retained slot once the handoff is stored and the session is archived"
#[test]
fn frees_the_retained_slot_once_the_session_is_archived() {
    let mut pool = pool_with(1, 8);
    let parked = session(CompanySessionStatus::Parked);
    pool.upsert(parked.clone());
    assert_eq!(pool.counts().retained, 1);
    pool.upsert(CompanySession {
        status: CompanySessionStatus::Archived,
        handoff_artifact_id: Some(uuid()),
        ..parked
    });
    let counts = pool.counts();
    assert_eq!((counts.retained, counts.archived), (0, 1));
    assert!(matches!(
        pool.plan(&request(CompanyRole::Worker, &uuid(), "model")),
        AllocationDecision::Allocate { .. }
    ));
}

// Node: "exchanges an archived session for a parked one without losing either id"
#[test]
fn exchanges_an_archived_session_for_a_parked_one() {
    let mut pool = pool_with(1, 8);
    let archived = coded("PA-S0001", CompanySessionStatus::Archived, 0);
    let parked = coded("PA-S0002", CompanySessionStatus::Parked, 0);
    pool.upsert(archived.clone());
    pool.upsert(parked.clone());
    pool.exchange_slots(&archived.id, &parked.id).unwrap();
    assert_eq!(
        pool.get(&archived.id).unwrap().status,
        CompanySessionStatus::Parked
    );
    assert_eq!(
        pool.get(&parked.id).unwrap().status,
        CompanySessionStatus::Archived
    );
    // Positions survive the exchange.
    assert_eq!(pool.list()[0].id, archived.id);
}

#[test]
fn exchange_refuses_unknown_unarchived_or_unparked_sessions_with_node_codes() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let archived = coded("PA-S0001", CompanySessionStatus::Archived, 0);
    let idle = coded("PA-S0002", CompanySessionStatus::Idle, 0);
    pool.upsert(archived.clone());
    pool.upsert(idle.clone());
    let code =
        |pool: &mut SessionPool, a: &str, b: &str| pool.exchange_slots(a, b).unwrap_err().code;
    assert_eq!(
        code(&mut pool, &archived.id, "missing"),
        "company_session_unknown"
    );
    assert_eq!(
        code(&mut pool, &idle.id, &archived.id),
        "company_session_not_archived"
    );
    assert_eq!(
        code(&mut pool, &archived.id, &idle.id),
        "company_session_not_parked"
    );
    assert_eq!(
        pool.get(&idle.id).unwrap().status,
        CompanySessionStatus::Idle
    );
}

// Node: "drops an archived session from the hot view without freeing its retained slot"
#[test]
fn drops_an_archived_session_from_the_hot_view() {
    let mut pool = pool_with(2, 8);
    let archived = coded("PA-S0001", CompanySessionStatus::Archived, 0);
    pool.upsert(archived.clone());
    pool.upsert(coded("PA-S0002", CompanySessionStatus::Parked, 0));
    pool.remove(&archived.id);
    assert!(pool.get(&archived.id).is_none());
    let counts = pool.counts();
    assert_eq!((counts.retained, counts.archived), (1, 0));
}

// Node: "queues new work when every runner is busy"
#[test]
fn queues_new_work_when_every_runner_is_busy() {
    let mut pool = pool_with(10, 2);
    let first = session(CompanySessionStatus::Busy);
    let second = session(CompanySessionStatus::Busy);
    pool.upsert(first.clone());
    pool.upsert(second.clone());
    let decision = pool.plan(&request(CompanyRole::Qa, &uuid(), "model"));
    assert_eq!(
        queue_of(&decision),
        (PoolQueueCode::LiveLimit, vec![first.id, second.id])
    );
    let AllocationDecision::Queue { detail, .. } = decision else {
        panic!()
    };
    assert_eq!(
        detail,
        "All 2 live runners are in use. Park an idle role to start new work."
    );
}

// Node: "admits work that only needs a retained slot while all runners are busy"
#[test]
fn admits_work_that_only_needs_a_retained_slot_while_all_runners_are_busy() {
    let mut pool = pool_with(10, 1);
    pool.upsert(session(CompanySessionStatus::Busy));
    let mut wanted = request(CompanyRole::Worker, &uuid(), "model");
    wanted.require_live_runner = Some(false);
    let AllocationDecision::Allocate { mint, reason, .. } = pool.plan(&wanted) else {
        panic!("expected allocate");
    };
    assert_eq!(mint.status, CompanySessionStatus::Parked);
    assert_eq!(
        reason,
        format!(
            "Retained 2/10; new session for workstream {}.",
            wanted.workstream_id
        )
    );
}

// Node: "counts a paused session as live but a parked one as free"
#[test]
fn counts_a_paused_session_as_live_but_a_parked_one_as_free() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    pool.upsert(session(CompanySessionStatus::Paused));
    pool.upsert(session(CompanySessionStatus::Parked));
    assert_eq!(pool.live_count(), 1);
    let live: Vec<_> = pool
        .list()
        .iter()
        .filter(|entry| session_holds_runner(entry))
        .map(|entry| entry.status)
        .collect();
    assert_eq!(live, [CompanySessionStatus::Paused]);
}

#[test]
fn pool_full_names_every_retained_session_in_node_words() {
    let mut pool = pool_with(1, 8);
    let busy = session(CompanySessionStatus::Busy);
    pool.upsert(busy.clone());
    let AllocationDecision::Queue {
        code,
        detail,
        blocked_by,
    } = pool.plan(&fresh_worker())
    else {
        panic!()
    };
    assert_eq!((code.as_str(), blocked_by), ("pool_full", vec![busy.id]));
    assert_eq!(
        detail,
        "Cả 1 phiên đang giữ đều đang bận, đang chờ phản hồi, hoặc đã được ghim. Hãy giải phóng hoặc lưu trữ một phiên để chạy công việc mới."
    );
}

// Node: "parks an idle session only after the idle threshold"
#[test]
fn parks_an_idle_session_only_after_the_idle_threshold() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let idle = session(CompanySessionStatus::Idle);
    pool.upsert(idle.clone());
    assert_eq!(
        pool.plan_park(&idle.id, &[], &[], T0 + IDLE_MS - 1),
        ParkDecision::Refuse(ParkRefusal::NotIdleLongEnough)
    );
    assert_eq!(
        pool.plan_park(&idle.id, &[], &[], T0 + IDLE_MS),
        ParkDecision::Park
    );
}

// Node: "refuses to park a session with a pending question or an attached terminal"
#[test]
fn refuses_to_park_a_session_with_a_pending_question_or_an_attached_terminal() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let idle = session(CompanySessionStatus::Idle);
    pool.upsert(idle.clone());
    let now = T0 + IDLE_MS;
    assert_eq!(
        pool.plan_park(&idle.id, &[question(&idle.id)], &[], now),
        ParkDecision::Refuse(ParkRefusal::PendingQuestion)
    );
    assert_eq!(
        pool.plan_park(&idle.id, &[], std::slice::from_ref(&idle.id), now),
        ParkDecision::Refuse(ParkRefusal::TerminalAttached)
    );
}

#[test]
fn park_refusals_cover_unknown_busy_tasked_and_unparsable_sessions() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let busy = session(CompanySessionStatus::Busy);
    let tasked = CompanySession {
        active_task_id: Some(uuid()),
        ..session(CompanySessionStatus::Idle)
    };
    let garbled = CompanySession {
        last_used_at: "yesterday".to_owned(),
        ..session(CompanySessionStatus::Idle)
    };
    for entry in [&busy, &tasked, &garbled] {
        pool.upsert(entry.clone());
    }
    let refusal = |id: &str| match pool.plan_park(id, &[], &[], T0 + IDLE_MS * 10) {
        ParkDecision::Refuse(reason) => reason.as_str(),
        ParkDecision::Park => "park",
    };
    assert_eq!(
        [
            refusal("missing"),
            refusal(&busy.id),
            refusal(&tasked.id),
            refusal(&garbled.id)
        ],
        [
            "unknown_session",
            "status_not_parkable",
            "has_active_task",
            "not_idle_long_enough"
        ]
    );
}

// Node: "ranks park candidates oldest first and never lists one that is still busy"
#[test]
fn ranks_park_candidates_oldest_first_and_never_lists_a_busy_one() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let older = coded("PA-S0001", CompanySessionStatus::Idle, -30_000);
    let newer = coded("PA-S0002", CompanySessionStatus::Idle, -1000);
    let busy = coded("PA-S0003", CompanySessionStatus::Busy, -30_000);
    for entry in [newer, busy, older] {
        pool.upsert(entry);
    }
    let codes: Vec<String> = pool
        .park_candidates(&[], &[], T0 + IDLE_MS)
        .into_iter()
        .map(|entry| entry.code)
        .collect();
    assert_eq!(codes, ["PA-S0001", "PA-S0002"]);
}

#[test]
fn archive_candidates_break_age_ties_by_code_and_skip_tasked_sessions() {
    let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
    let second = coded("PA-S0002", CompanySessionStatus::Parked, 0);
    let first = coded("PA-S0001", CompanySessionStatus::Parked, 0);
    let tasked = CompanySession {
        active_task_id: Some(uuid()),
        ..coded("PA-S0000", CompanySessionStatus::Parked, -5000)
    };
    for entry in [second, first, tasked] {
        pool.upsert(entry);
    }
    let codes: Vec<String> = pool
        .archive_candidates(&BTreeSet::new())
        .into_iter()
        .map(|entry| entry.code)
        .collect();
    assert_eq!(codes, ["PA-S0001", "PA-S0002"]);
}

#[test]
fn squad_workstreams_are_recognised_by_either_prefix() {
    assert!(is_squad_workstream("squad-abc") && is_squad_workstream("squad:abc"));
    assert!(!is_squad_workstream("worker-squad-abc"));
}

#[test]
fn parses_the_iso_timestamps_date_parse_accepts() {
    assert_eq!(parse_iso_millis("2026-01-01T00:00:00.000Z"), Some(T0));
    assert_eq!(parse_iso_millis(&at(-30_000)), Some(T0 - 30_000));
    assert_eq!(parse_iso_millis("2026-01-01"), Some(T0));
    assert_eq!(parse_iso_millis("2026-01-01T07:00+07:00"), Some(T0));
    assert_eq!(
        parse_iso_millis("2026-01-01T00:00:00.1234Z"),
        Some(T0 + 123)
    );
    assert_eq!(parse_iso_millis("1969-12-31T23:59:59.999Z"), Some(-1));
    for bad in [
        "",
        "yesterday",
        "2026-02-30T00:00:00Z",
        "2026-13-01",
        "2026-01-01T24:30:00Z",
        "2026-01-01T00:00:00",
        "2026-01-01T00:00:00.Z",
    ] {
        assert_eq!(parse_iso_millis(bad), None, "{bad}");
    }
}
