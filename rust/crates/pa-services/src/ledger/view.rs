//! View assembly (`view.ts`): pure. Turns ledger rows, git scans and overlap
//! scans into the `LedgerView` the board renders: what counts as live, which
//! checkout a session sits in, which notices and main writes show.

use std::collections::{HashMap, HashSet};

use pa_protocol::messages::{
    LedgerDatabaseStatus, LedgerMainWrite, LedgerMergeBlock, LedgerNotice, LedgerOverlapScan,
    LedgerPending, LedgerRepo, LedgerSession, LedgerSpamRule, LedgerUnscannedFolder, LedgerView,
    LedgerWorktree,
};
use sha2::{Digest, Sha256};

use super::constants::{
    CALLS_LONG_MS, CALLS_SHORT_MS, DAY_MS, DEFAULT_AGENT_KIND, ENDED_SESSIONS_MAX, MAIN_WRITES_MAX,
    NOTICE_CONTENT_MAX, NOTICES_MAX, PENDING_MAX, SESSION_LIVE_MS, SPAM_CALLS_PER_WINDOW,
    SPAM_LOOKBACK_MINUTES, SPAM_SAME_INTENT_PER_WINDOW, SPAM_WINDOW_MINUTES,
};
use super::db::{EventRow, NoticeRow, PendingRow, SessionRow};
use super::git::{RepoScan, WorktreeState};
use super::spam::{SpamCall, evaluate};
use super::text::{basename, format_time, js_prefix, normalize_path, parse_time, path_key};

/// The spam rule the view and the timeline apply.
pub(crate) fn spam_rule() -> LedgerSpamRule {
    LedgerSpamRule {
        window_minutes: SPAM_WINDOW_MINUTES,
        calls_per_window: SPAM_CALLS_PER_WINDOW,
        same_intent_per_window: SPAM_SAME_INTENT_PER_WINDOW,
        lookback_minutes: SPAM_LOOKBACK_MINUTES,
    }
}

/// Everything one view is built from.
pub(crate) struct ViewInput<'a> {
    pub(crate) now_ms: i64,
    pub(crate) database: LedgerDatabaseStatus,
    pub(crate) sessions: &'a [SessionRow],
    /// Events from the last day, every kind.
    pub(crate) events: &'a [EventRow],
    pub(crate) pending: &'a [PendingRow],
    pub(crate) notices: &'a [NoticeRow],
    pub(crate) main_writes: &'a [EventRow],
    pub(crate) repos: &'a [(String, RepoScan)],
    pub(crate) overlaps: Vec<LedgerOverlapScan>,
    pub(crate) merge_blocks: Vec<LedgerMergeBlock>,
    /// The open Company folder per repo or checkout path, keyed by `path_key`.
    pub(crate) folder_of: &'a HashMap<String, String>,
}

pub(crate) fn build(input: ViewInput<'_>) -> LedgerView {
    let mut by_session: HashMap<&str, Vec<&EventRow>> = HashMap::new();
    for event in input.events {
        by_session
            .entry(event.session_id.as_str())
            .or_default()
            .push(event);
    }
    let sessions: Vec<LedgerSession> = shown_sessions(
        input.sessions,
        input.notices,
        input.main_writes,
        input.pending,
    )
    .into_iter()
    .map(|row| {
        session_view(
            row,
            by_session
                .get(row.session_id.as_str())
                .map_or(&[][..], Vec::as_slice),
            input.now_ms,
        )
    })
    .collect();
    let mut by_checkout: HashMap<String, Vec<String>> = HashMap::new();
    for session in sessions.iter().filter(|session| session.open) {
        if let Some(checkout) = &session.checkout {
            by_checkout
                .entry(path_key(checkout))
                .or_default()
                .push(session.session_id.clone());
        }
    }
    let folder = |raw: &str| input.folder_of.get(&path_key(raw)).cloned();
    let mut repos = Vec::new();
    let mut unscanned_folders = Vec::new();
    for (raw, scan) in input.repos {
        let repo = normalize_path(raw);
        let RepoScan::Repo { worktrees } = scan else {
            unscanned_folders.push(LedgerUnscannedFolder {
                workspace_path: folder(&repo),
                path: repo,
            });
            continue;
        };
        repos.push(LedgerRepo {
            name: basename(&repo),
            workspace_path: folder(&repo),
            worktrees: worktrees
                .iter()
                .map(|worktree| {
                    worktree_view(
                        worktree,
                        folder(&worktree.path),
                        by_checkout
                            .get(&path_key(&worktree.path))
                            .cloned()
                            .unwrap_or_default(),
                    )
                })
                .collect(),
            repo,
        });
    }
    LedgerView {
        generated_at: format_time(input.now_ms),
        database: input.database,
        repos,
        unscanned_folders,
        sessions,
        pending: input
            .pending
            .iter()
            .take(PENDING_MAX)
            .map(pending_view)
            .collect(),
        notices: notice_views(input.notices),
        main_writes: main_write_views(input.main_writes, input.now_ms),
        overlaps: input.overlaps,
        merge_blocks: input.merge_blocks,
        spam_rule: spam_rule(),
    }
}

/// The rows the view shows, in their order (open first, then the newest): every open session,
/// the newest ended ones, and any other that a notice, a main write or a pending checkout names.
fn shown_sessions<'a>(
    rows: &'a [SessionRow],
    notices: &[NoticeRow],
    main_writes: &[EventRow],
    pending: &[PendingRow],
) -> Vec<&'a SessionRow> {
    let named: HashSet<&str> = notices
        .iter()
        .flat_map(|row| [Some(row.to_session.as_str()), row.from_session.as_deref()])
        .chain(main_writes.iter().map(|row| Some(row.session_id.as_str())))
        .chain(pending.iter().map(|row| row.session_id.as_deref()))
        .flatten()
        .collect();
    let mut ended = 0;
    rows.iter()
        .filter(|row| {
            if row.ended_at.is_none() {
                return true;
            }
            ended += 1;
            ended <= ENDED_SESSIONS_MAX || named.contains(row.session_id.as_str())
        })
        .collect()
}

/// The view as the fleet reads it, which looks at open sessions only: a ledger keeps every
/// session that ever ran, tens of thousands of them.
pub(crate) fn with_open_sessions(mut view: LedgerView) -> LedgerView {
    view.sessions.retain(|session| session.open);
    view
}

/// Digest of the view without its timestamp: an equal digest means nothing changed.
pub(crate) fn content_digest(view: &mut LedgerView) -> [u8; 32] {
    let generated_at = std::mem::take(&mut view.generated_at);
    let mut hashed = Hashed(Sha256::new());
    // Neither the writer nor the view's fields can fail.
    let _ = serde_json::to_writer(&mut hashed, view);
    view.generated_at = generated_at;
    hashed.0.finalize().into()
}

/// Hashes what is written to it, so the JSON of a view is never held whole.
struct Hashed(Sha256);

impl std::io::Write for Hashed {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn worktree_view(
    worktree: &WorktreeState,
    workspace_path: Option<String>,
    session_ids: Vec<String>,
) -> LedgerWorktree {
    LedgerWorktree {
        path: worktree.path.clone(),
        workspace_path,
        name: worktree.name.clone(),
        branch: worktree.branch.clone(),
        head: worktree.head.clone(),
        is_main: worktree.is_main,
        ahead: worktree.ahead,
        behind: worktree.behind,
        dirty_count: worktree.dirty_count,
        dirty_files: worktree.dirty_files.clone(),
        merged: worktree.merged,
        has_upstream: worktree.has_upstream,
        unpushed: worktree.unpushed,
        last_commit_subject: worktree.last_commit_subject.clone(),
        last_commit_at: worktree.last_commit_at.clone(),
        session_ids,
        git_error: worktree.git_error.clone(),
    }
}

fn pending_view(row: &PendingRow) -> LedgerPending {
    LedgerPending {
        checkout: normalize_path(&row.checkout),
        session_id: row.session_id.clone(),
        branch: row.branch.clone(),
        dirty: row.dirty,
        unpushed: row.unpushed,
        not_in_main: row.not_in_main,
        has_remote: row.has_remote,
        ts: row.ts.clone(),
    }
}

/// Newest first: by timestamp text, then by row id.
fn newest_first<T>(rows: &mut [&T], key: impl Fn(&T) -> (&str, i64)) {
    rows.sort_by(|a, b| {
        let (a_ts, a_id) = key(a);
        let (b_ts, b_id) = key(b);
        b_ts.cmp(a_ts).then(b_id.cmp(&a_id))
    });
}

fn notice_views(rows: &[NoticeRow]) -> Vec<LedgerNotice> {
    let mut open: Vec<&NoticeRow> = rows.iter().filter(|row| row.delivered == 0).collect();
    newest_first(&mut open, |row| (row.ts.as_str(), row.id));
    open.into_iter()
        .take(NOTICES_MAX)
        .map(|row| LedgerNotice {
            id: row.id,
            ts: row.ts.clone(),
            to_session: row.to_session.clone(),
            from_session: row.from_session.clone(),
            rel_key: row.rel_key.clone(),
            content: js_prefix(&row.content, NOTICE_CONTENT_MAX),
        })
        .collect()
}

fn main_write_views(rows: &[EventRow], now_ms: i64) -> Vec<LedgerMainWrite> {
    let cutoff = now_ms - DAY_MS;
    let mut recent: Vec<&EventRow> = rows
        .iter()
        .filter(|row| {
            row.is_main_checkout
                && (row.kind == "edit" || row.kind == "write")
                && parse_time(Some(&row.ts)).is_some_and(|t| t >= cutoff)
        })
        .collect();
    newest_first(&mut recent, |row| (row.ts.as_str(), row.id));
    recent
        .into_iter()
        .take(MAIN_WRITES_MAX)
        .map(|row| LedgerMainWrite {
            session_id: row.session_id.clone(),
            ts: row.ts.clone(),
            tool: row.tool.clone(),
            path: row.path.clone(),
            intent: row.intent.clone(),
        })
        .collect()
}

/// The latest event (by time text, then id) that `keep` accepts.
fn latest_where<'a>(
    events: &[&'a EventRow],
    keep: impl Fn(&EventRow) -> bool,
) -> Option<&'a EventRow> {
    let mut latest: Option<&EventRow> = None;
    for event in events.iter().copied().filter(|event| keep(event)) {
        if latest
            .is_none_or(|best| event.ts > best.ts || (event.ts == best.ts && event.id > best.id))
        {
            latest = Some(event);
        }
    }
    latest
}

fn filled(value: Option<&String>) -> bool {
    value.is_some_and(|text| !text.is_empty())
}

fn session_view(row: &SessionRow, events: &[&EventRow], now_ms: i64) -> LedgerSession {
    let last_call = latest_where(events, |event| event.kind != "session");
    let last_intent = latest_where(events, |event| {
        event.kind != "session" && filled(event.intent.as_ref())
    });
    let checkout_event = latest_where(events, |event| filled(event.checkout.as_ref()));
    let repo_event = latest_where(events, |event| filled(event.repo.as_ref()));
    let mut calls5m = 0;
    let mut calls30m = 0;
    let mut spam_calls = Vec::new();
    for event in events.iter().filter(|event| event.kind != "session") {
        let Some(t_ms) = parse_time(Some(&event.ts)) else {
            continue;
        };
        if t_ms >= now_ms - CALLS_SHORT_MS {
            calls5m += 1;
        }
        if t_ms >= now_ms - CALLS_LONG_MS {
            calls30m += 1;
            spam_calls.push(SpamCall {
                t_ms,
                intent: event.intent.clone(),
            });
        }
    }
    let verdict = evaluate(&spam_calls, &spam_rule());
    let open = !filled(row.ended_at.as_ref());
    let live = open
        && parse_time(row.heartbeat.as_deref())
            .is_some_and(|beat| beat >= now_ms - SESSION_LIVE_MS);
    LedgerSession {
        session_id: row.session_id.clone(),
        agent_kind: row
            .agent_kind
            .clone()
            .unwrap_or_else(|| DEFAULT_AGENT_KIND.to_owned()),
        agent_name: row.agent_name.clone().unwrap_or_default(),
        parent_id: Some(row.parent_id.clone()),
        open,
        live,
        state: row.state.clone().unwrap_or_default(),
        cwd: row.cwd.clone().unwrap_or_default(),
        repo: repo_event
            .and_then(|event| event.repo.as_deref())
            .map(normalize_path),
        checkout: checkout_event
            .and_then(|event| event.checkout.as_deref())
            .map(normalize_path),
        branch: checkout_event.and_then(|event| event.branch.clone()),
        last_intent: last_intent.and_then(|event| event.intent.clone()),
        last_call_at: last_call.map(|event| event.ts.clone()),
        calls5m,
        calls30m,
        spamming: verdict.spamming,
        spam_reason: verdict.reason,
        pid: row.pid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alloc_probe::heap_of;

    fn session(id: &str, ended: Option<&str>, heartbeat: Option<String>) -> SessionRow {
        SessionRow {
            session_id: id.to_owned(),
            ended_at: ended.map(str::to_owned),
            heartbeat,
            ..SessionRow::default()
        }
    }

    fn view(sessions: &[SessionRow], events: &[EventRow], now_ms: i64) -> LedgerView {
        build(ViewInput {
            now_ms,
            database: LedgerDatabaseStatus {
                state: pa_protocol::messages::LedgerDatabaseStatusState::Ok,
                error: None,
            },
            sessions,
            events,
            pending: &[],
            notices: &[],
            main_writes: &[],
            repos: &[],
            overlaps: Vec::new(),
            merge_blocks: Vec::new(),
            folder_of: &HashMap::new(),
        })
    }

    #[test]
    fn a_fresh_heartbeat_should_make_an_open_session_live() {
        let now = 1_765_000_000_000;
        let built = view(
            &[session("s", None, Some(format_time(now - 1_000)))],
            &[],
            now,
        );
        assert!(built.sessions[0].live && built.sessions[0].open);
    }

    /// TC-CPU-LEDGER-01: a ledger in use holds tens of thousands of ended sessions, and the view
    /// goes to every page each poll.
    #[test]
    fn the_view_should_hold_every_open_session_and_only_the_newest_ended_ones() {
        let mut rows = vec![session("open", None, None)];
        rows.extend(
            (0..ENDED_SESSIONS_MAX + 50).map(|n| session(&format!("e{n}"), Some("x"), None)),
        );
        let built = view(&rows, &[], 1_765_000_000_000);
        let ids: Vec<&str> = built
            .sessions
            .iter()
            .map(|s| s.session_id.as_str())
            .collect();
        let last = format!("e{}", ENDED_SESSIONS_MAX - 1);
        assert_eq!(
            (ids.len(), ids[0], *ids.last().unwrap()),
            (ENDED_SESSIONS_MAX + 1, "open", last.as_str())
        );
    }

    /// TC-CPU-LEDGER-02
    #[test]
    fn an_old_session_a_notice_names_should_stay_in_the_view() {
        let rows: Vec<SessionRow> = (0..ENDED_SESSIONS_MAX + 50)
            .map(|n| session(&format!("e{n}"), Some("x"), None))
            .collect();
        let old = format!("e{}", ENDED_SESSIONS_MAX + 40);
        let notices = [NoticeRow {
            to_session: old.clone(),
            ..NoticeRow::default()
        }];
        let kept = shown_sessions(&rows, &notices, &[], &[]);
        assert!(kept.iter().any(|row| row.session_id == old));
    }

    /// TC-RAM-LEDGER-02
    #[test]
    fn the_fleet_view_should_hold_open_sessions_only() {
        let rows = [
            session("open", None, None),
            session("ended", Some("x"), None),
        ];
        let kept = with_open_sessions(view(&rows, &[], 1_765_000_000_000));
        let ids: Vec<&str> = kept
            .sessions
            .iter()
            .map(|s| s.session_id.as_str())
            .collect();
        assert_eq!(ids, ["open"]);
    }

    /// TC-RAM-LEDGER-01: the view of a big ledger is several MB; telling whether it changed
    /// neither copies it nor keeps its text.
    #[test]
    fn the_digest_should_tell_content_apart_from_time_without_copying_the_view() {
        let rows: Vec<SessionRow> = (0..2_000)
            .map(|n| session(&format!("session-{n}"), None, None))
            .collect();
        let now = 1_765_000_000_000;
        let (mut early, mut late) = (view(&rows, &[], now), view(&rows, &[], now + 5_000));
        let mut other = view(&rows[1..], &[], now);
        let (digest, allocated, _) = heap_of(|| content_digest(&mut early));
        assert_eq!(digest, content_digest(&mut late));
        assert_ne!(digest, content_digest(&mut other));
        assert_ne!(early.generated_at, late.generated_at);
        assert_ne!(early.generated_at, "");
        assert!(allocated < 64 * 1024, "{allocated}");
    }

    #[test]
    fn an_ended_session_should_not_be_open() {
        let now = 1_765_000_000_000;
        let built = view(&[session("s", Some("x"), Some(format_time(now)))], &[], now);
        assert!(!built.sessions[0].open && !built.sessions[0].live);
    }

    #[test]
    fn the_latest_checkout_event_should_place_the_session() {
        let now = 1_765_000_000_000;
        let event = |id: i64, checkout: &str| EventRow {
            id,
            ts: format_time(now - 60_000),
            session_id: "s".to_owned(),
            kind: "edit".to_owned(),
            checkout: Some(checkout.to_owned()),
            ..EventRow::default()
        };
        let built = view(
            &[session("s", None, None)],
            &[event(1, "C:\\a"), event(2, "C:\\b\\")],
            now,
        );
        assert_eq!(built.sessions[0].checkout.as_deref(), Some("C:/b"));
    }
}
