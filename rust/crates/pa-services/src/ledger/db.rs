//! Read-only access to the activity ledger (`ledgerDb.ts`). omp writes it
//! while the board reads, so each query is one short read-only statement; a
//! failed read reports `unreadable` and closes the handle, and a missing file
//! is reported, never created.

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pa_protocol::messages::{LedgerDatabaseStatus, LedgerDatabaseStatusState, LedgerFileTouch};
use rusqlite::Connection;
use rusqlite::types::{Value, ValueRef};

use super::constants::{
    AGENT_MESSAGES_MAX, DAY_MS, FILE_HISTORY_MAX, MAIN_WRITES_MAX, NOTICES_MAX, PENDING_MAX,
    SQLITE_BUSY_TIMEOUT,
};
use super::text::{format_time, now_ms, path_key};

/// One `sessions` row.
#[derive(Debug, Clone, Default)]
pub(crate) struct SessionRow {
    pub(crate) session_id: String,
    pub(crate) pid: Option<i64>,
    pub(crate) cwd: Option<String>,
    pub(crate) agent_kind: Option<String>,
    pub(crate) agent_name: Option<String>,
    /// The agent name of the spawner, not a session id.
    pub(crate) parent_id: Option<String>,
    /// The session's transcript; a subagent's sits in a folder named after its parent's file.
    pub(crate) session_file: Option<String>,
    pub(crate) started_at: Option<String>,
    pub(crate) last_seen: Option<String>,
    pub(crate) ended_at: Option<String>,
    pub(crate) state: Option<String>,
    pub(crate) heartbeat: Option<String>,
}

/// One `events` row.
#[derive(Debug, Clone, Default)]
pub(crate) struct EventRow {
    pub(crate) id: i64,
    pub(crate) ts: String,
    pub(crate) session_id: String,
    pub(crate) kind: String,
    pub(crate) tool: Option<String>,
    pub(crate) path: Option<String>,
    pub(crate) path_key: Option<String>,
    pub(crate) repo: Option<String>,
    pub(crate) checkout: Option<String>,
    pub(crate) is_main_checkout: bool,
    pub(crate) branch: Option<String>,
    pub(crate) intent: Option<String>,
}

/// One `pending` row.
#[derive(Debug, Clone)]
pub(crate) struct PendingRow {
    pub(crate) checkout: String,
    pub(crate) session_id: Option<String>,
    pub(crate) branch: Option<String>,
    pub(crate) dirty: i64,
    pub(crate) unpushed: i64,
    pub(crate) not_in_main: i64,
    pub(crate) has_remote: bool,
    pub(crate) ts: String,
}

/// One `notices` row, with the sending and receiving sessions' kind and folder for messages.
#[derive(Debug, Clone, Default)]
pub(crate) struct NoticeRow {
    pub(crate) id: i64,
    pub(crate) ts: String,
    pub(crate) to_session: String,
    pub(crate) from_session: Option<String>,
    pub(crate) rel_key: Option<String>,
    pub(crate) content: String,
    pub(crate) delivered: i64,
    pub(crate) from_kind: Option<String>,
    pub(crate) from_cwd: Option<String>,
    pub(crate) to_kind: Option<String>,
    pub(crate) to_cwd: Option<String>,
}

const SESSIONS_SQL: &str = "SELECT session_id, pid, cwd, agent_kind, agent_name, parent_id, session_file, started_at, \
    last_seen, ended_at, state, heartbeat FROM sessions";
/// The sessions are one full scan, 26 000 rows of them on a ledger in use: the views that refresh
/// together share one read. Sorted here, as `ORDER BY` spills that many rows into a file each time.
const SESSIONS_HELD: Duration = Duration::from_secs(10);
/// omp's ledger has no index on time, so events are only walked by row id, which grows with time:
/// a `WHERE ts` here would scan the table and sort it into a temporary file on every poll.
const EVENTS_BACK_SQL: &str = "SELECT id, ts, session_id, kind, tool, path, path_key, repo, checkout, is_main_checkout, \
    branch, intent FROM events WHERE id <= ?1 ORDER BY id DESC";
const EVENTS_NEW_SQL: &str = "SELECT id, ts, session_id, kind, tool, path, path_key, repo, checkout, is_main_checkout, \
    branch, intent FROM events WHERE id > ?1 ORDER BY id";
const EVENTS_LAST_SQL: &str = "SELECT max(id) FROM events";
/// This many older rows in a row end a walk back: writers may be a little out of order.
const OLDER_RUN_MAX: usize = 1_000;
/// Events this recent are held between polls, so each poll reads only what is new.
const HELD_MS: i64 = DAY_MS + 60 * 60_000;
/// Rows that left the held window are dropped this many at a time.
const TRIM_AT: usize = 1_000;
/// Columns of the event queries that a filter reads before the row is built.
const TS: usize = 1;
const KIND: usize = 3;
const PATH: usize = 5;
const CHECKOUT: usize = 8;
const PENDING_SQL: &str = "SELECT checkout, session_id, branch, dirty, unpushed, not_in_main, has_remote, ts \
    FROM pending ORDER BY ts DESC LIMIT ?1";
const NOTICES_SQL: &str = "SELECT id, ts, to_session, from_session, rel_key, content, delivered FROM notices \
    WHERE delivered = 0 ORDER BY ts DESC, id DESC LIMIT ?1";
const AGENT_MESSAGES_SQL: &str = "SELECT n.id, n.ts, n.to_session, n.from_session, n.rel_key, n.content, n.delivered, \
    sf.agent_kind AS from_kind, sf.cwd AS from_cwd, st.agent_kind AS to_kind, st.cwd AS to_cwd \
    FROM notices n LEFT JOIN sessions sf ON sf.session_id = n.from_session \
    LEFT JOIN sessions st ON st.session_id = n.to_session \
    WHERE n.rel_key LIKE 'msg:%' AND n.ts >= ?1 ORDER BY n.ts DESC, n.id DESC LIMIT ?2";
const FILE_HISTORY_SQL: &str = "SELECT e.ts, e.session_id, s.agent_kind, s.agent_name, e.branch, e.checkout, e.tool, e.intent \
    FROM events e LEFT JOIN sessions s ON s.session_id = e.session_id \
    WHERE e.path_key = ?1 AND e.ts >= ?2 ORDER BY e.ts DESC, e.id DESC LIMIT ?3";

/// Most rows any query keeps, whatever it asked for: the day's events of a busy ledger stay bounded.
const ROWS_MAX: usize = 200_000;

/// One row of a query's answer, read in place by column number (the order the query names them),
/// loosely: a column of another type counts as absent.
struct Row<'a>(&'a rusqlite::Row<'a>);

impl Row<'_> {
    fn str(&self, column: usize) -> Option<&str> {
        match self.0.get_ref(column) {
            Ok(ValueRef::Text(text)) => std::str::from_utf8(text).ok(),
            _ => None,
        }
    }

    fn text(&self, column: usize) -> Option<String> {
        self.str(column).map(str::to_owned)
    }

    fn required_text(&self, column: usize) -> String {
        self.text(column).unwrap_or_default()
    }

    fn number(&self, column: usize) -> Option<i64> {
        match self.0.get_ref(column) {
            Ok(ValueRef::Integer(value)) => Some(value),
            #[expect(
                clippy::cast_possible_truncation,
                reason = "ledger counts and ids are whole numbers"
            )]
            Ok(ValueRef::Real(value)) => Some(value as i64),
            _ => None,
        }
    }
}

/// A window of events, oldest first, shared with the held rows it was cut from.
#[derive(Debug, Clone, Default)]
pub(crate) struct Events {
    rows: Arc<Vec<EventRow>>,
    from: usize,
}

impl Deref for Events {
    type Target = [EventRow];

    fn deref(&self) -> &[EventRow] {
        &self.rows[self.from..]
    }
}

impl From<Vec<EventRow>> for Events {
    fn from(rows: Vec<EventRow>) -> Self {
        Self {
            rows: Arc::new(rows),
            from: 0,
        }
    }
}

/// The recent events read so far, and the last row id seen.
struct Held {
    rows: Arc<Vec<EventRow>>,
    last_id: i64,
}

/// The read-only ledger source; opened on first use, reopened after a failed read.
pub(crate) struct Source {
    path: PathBuf,
    db: Option<Connection>,
    status: LedgerDatabaseStatus,
    held: Option<Held>,
    sessions: Option<(Instant, Vec<SessionRow>)>,
}

fn status(state: LedgerDatabaseStatusState, error: Option<String>) -> LedgerDatabaseStatus {
    LedgerDatabaseStatus { state, error }
}

impl Source {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            db: None,
            status: status(LedgerDatabaseStatusState::Missing, None),
            held: None,
            sessions: None,
        }
    }

    pub(crate) fn status(&self) -> LedgerDatabaseStatus {
        self.status.clone()
    }

    /// Open sessions first, then the newest; at most `SESSIONS_HELD` old.
    pub(crate) fn session_rows(&mut self) -> Vec<SessionRow> {
        match &self.sessions {
            Some((at, rows)) if at.elapsed() < SESSIONS_HELD => rows.clone(),
            _ => self.fresh_session_rows(),
        }
    }

    /// `session_rows` as they are now, for a command that acts on one.
    pub(crate) fn fresh_session_rows(&mut self) -> Vec<SessionRow> {
        let mut rows = self.read(SESSIONS_SQL, &[], |row| {
            Some(SessionRow {
                session_id: row.required_text(0),
                pid: row.number(1),
                cwd: row.text(2),
                agent_kind: row.text(3),
                agent_name: row.text(4),
                parent_id: row.text(5),
                session_file: row.text(6),
                started_at: row.text(7),
                last_seen: row.text(8),
                ended_at: row.text(9),
                state: row.text(10),
                heartbeat: row.text(11),
            })
        });
        rows.sort_by(|a, b| session_order(b).cmp(&session_order(a)));
        let ok = self.status.state == LedgerDatabaseStatusState::Ok;
        self.sessions = ok.then(|| (Instant::now(), rows.clone()));
        rows
    }

    /// The newest `ROWS_MAX` events since `since`, oldest first: a busy day drops its oldest rows, never its newest.
    pub(crate) fn event_rows(&mut self, since: &str) -> Events {
        let horizon = format_time(now_ms() - HELD_MS);
        if since < horizon.as_str() {
            return self.walk_back(since, i64::MAX, |_| true).0.into();
        }
        self.catch_up(&horizon);
        let Some(held) = &self.held else {
            return Events::default();
        };
        Events {
            rows: Arc::clone(&held.rows),
            from: held.rows.partition_point(|row| row.ts.as_str() < since),
        }
    }

    /// The edits of `event_rows(since)` that name a file, in `checkout` or in no known checkout.
    pub(crate) fn checkout_edits(&mut self, since: &str, checkout: &str) -> Vec<EventRow> {
        let key = path_key(checkout);
        let (rows, _) = self.walk_back(since, i64::MAX, |row| {
            matches!(row.str(KIND), Some("edit" | "write"))
                && row.str(PATH).is_some()
                && row.str(CHECKOUT).is_none_or(|c| path_key(c) == key)
        });
        rows
    }

    /// The newest edits of a main checkout since `since`, newest first.
    pub(crate) fn main_write_rows(&mut self, since: &str) -> Vec<EventRow> {
        self.event_rows(since)
            .iter()
            .rev()
            .filter(|row| row.is_main_checkout && matches!(row.kind.as_str(), "edit" | "write"))
            .take(MAIN_WRITES_MAX)
            .cloned()
            .collect()
    }

    /// Brings the held rows up to the newest row of the ledger.
    fn catch_up(&mut self, horizon: &str) {
        let newest = self.read(EVENTS_LAST_SQL, &[], |row| Some(row.number(0).unwrap_or(0)));
        let Some(&newest) = newest.first() else {
            self.held = None;
            return;
        };
        match self.held.take() {
            // Lower ids than before: the ledger was written anew.
            Some(held) if newest >= held.last_id => self.append_new(held, horizon),
            _ => {
                let (mut rows, whole) = self.walk_back(horizon, newest, |_| true);
                // Part of a day is not held: the next read starts over.
                if !whole {
                    return;
                }
                // A day of events is large: held without the room a growing list leaves over.
                rows.shrink_to(rows.len() + TRIM_AT);
                self.held = Some(Held {
                    rows: Arc::new(rows),
                    last_id: newest,
                });
            }
        }
    }

    fn append_new(&mut self, mut held: Held, horizon: &str) {
        let params = [Value::Integer(held.last_id)];
        let new = self.read(EVENTS_NEW_SQL, &params, |row| Some(event_row(row)));
        if self.status.state != LedgerDatabaseStatusState::Ok {
            return;
        }
        if !new.is_empty() {
            let rows = Arc::make_mut(&mut held.rows);
            for row in new {
                held.last_id = held.last_id.max(row.id);
                if row.ts.as_str() >= horizon {
                    if rows.len() == rows.capacity() {
                        rows.reserve_exact(TRIM_AT);
                    }
                    rows.push(row);
                }
            }
            sort_by_time(rows);
            let gone = rows
                .partition_point(|row| row.ts.as_str() < horizon)
                .max(rows.len().saturating_sub(ROWS_MAX));
            if gone >= TRIM_AT || rows.len() > ROWS_MAX {
                rows.drain(..gone);
            }
        }
        self.held = Some(held);
    }

    /// The rows at or before row `last` that are since `since` and that `keep` accepts, oldest
    /// first; the others are never built.
    fn walk_back(
        &mut self,
        since: &str,
        last: i64,
        keep: impl Fn(&Row<'_>) -> bool,
    ) -> (Vec<EventRow>, bool) {
        let mut out = Vec::new();
        let (mut recent, mut older) = (0, 0);
        let whole = self.visit(EVENTS_BACK_SQL, &[Value::Integer(last)], |row| {
            if row.str(TS).is_none_or(|ts| ts < since) {
                older += 1;
            } else {
                older = 0;
                recent += 1;
                if keep(row) {
                    out.push(event_row(row));
                }
            }
            recent < ROWS_MAX && older < OLDER_RUN_MAX
        });
        out.reverse();
        sort_by_time(&mut out);
        (out, whole)
    }

    pub(crate) fn pending_rows(&mut self) -> Vec<PendingRow> {
        self.read(PENDING_SQL, &[limit(PENDING_MAX)], |row| {
            Some(PendingRow {
                checkout: row.required_text(0),
                session_id: row.text(1),
                branch: row.text(2),
                dirty: row.number(3).unwrap_or(0),
                unpushed: row.number(4).unwrap_or(0),
                not_in_main: row.number(5).unwrap_or(0),
                has_remote: row.number(6).unwrap_or(0) != 0,
                ts: row.required_text(7),
            })
        })
    }

    pub(crate) fn notice_rows(&mut self) -> Vec<NoticeRow> {
        self.read(NOTICES_SQL, &[limit(NOTICES_MAX)], |row| {
            Some(notice_row(row))
        })
    }

    pub(crate) fn agent_message_rows(&mut self, since: &str) -> Vec<NoticeRow> {
        let params = [Value::Text(since.to_owned()), limit(AGENT_MESSAGES_MAX)];
        self.read(AGENT_MESSAGES_SQL, &params, |row| {
            Some(NoticeRow {
                from_kind: row.text(7),
                from_cwd: row.text(8),
                to_kind: row.text(9),
                to_cwd: row.text(10),
                ..notice_row(row)
            })
        })
    }

    pub(crate) fn file_history(&mut self, path_key: &str, since: &str) -> Vec<LedgerFileTouch> {
        let params = [
            Value::Text(path_key.to_owned()),
            Value::Text(since.to_owned()),
            limit(FILE_HISTORY_MAX),
        ];
        self.read(FILE_HISTORY_SQL, &params, |row| {
            Some(LedgerFileTouch {
                ts: row.required_text(0),
                session_id: row.required_text(1),
                agent_kind: row.text(2),
                agent_name: row.text(3),
                branch: row.text(4),
                checkout: row.text(5),
                tool: row.text(6),
                intent: row.text(7),
            })
        })
    }

    /// Runs one query and keeps what `build` makes of each row.
    fn read<T>(
        &mut self,
        sql: &str,
        params: &[Value],
        mut build: impl FnMut(&Row<'_>) -> Option<T>,
    ) -> Vec<T> {
        let mut out = Vec::new();
        let ok = self.visit(sql, params, |row| {
            out.extend(build(row));
            out.len() < ROWS_MAX
        });
        if ok { out } else { Vec::new() }
    }

    /// Shows each row to `each` until it says stop; a failure closes the handle so the next call reopens it.
    fn visit(&mut self, sql: &str, params: &[Value], each: impl FnMut(&Row<'_>) -> bool) -> bool {
        if !self.connect() {
            return false;
        }
        let Some(db) = self.db.as_ref() else {
            return false;
        };
        match query(db, sql, params, each) {
            Ok(()) => {
                self.status = status(LedgerDatabaseStatusState::Ok, None);
                true
            }
            Err(error) => {
                self.db = None;
                self.held = None;
                self.sessions = None;
                self.status = status(
                    LedgerDatabaseStatusState::Unreadable,
                    Some(error.to_string()),
                );
                false
            }
        }
    }

    fn connect(&mut self) -> bool {
        if self.db.is_some() {
            return true;
        }
        if !self.path.exists() {
            self.status = status(LedgerDatabaseStatusState::Missing, None);
            return false;
        }
        match pa_os::sqlite::open_read_only(&self.path, SQLITE_BUSY_TIMEOUT) {
            Ok(db) => {
                self.db = Some(db);
                self.status = status(LedgerDatabaseStatusState::Ok, None);
                true
            }
            Err(error) => {
                self.status = status(
                    LedgerDatabaseStatusState::Unreadable,
                    Some(error.to_string()),
                );
                false
            }
        }
    }
}

/// Greater for a row that is shown earlier.
fn session_order(row: &SessionRow) -> (bool, Option<&str>) {
    let seen = row.heartbeat.as_deref().or(row.last_seen.as_deref());
    (row.ended_at.is_none(), seen)
}

/// Puts rows that arrived late into place; a sorted slice, the usual one, costs one pass.
fn sort_by_time(rows: &mut [EventRow]) {
    if !rows.is_sorted_by(|a, b| (&a.ts, a.id) <= (&b.ts, b.id)) {
        rows.sort_by(|a, b| (&a.ts, a.id).cmp(&(&b.ts, b.id)));
    }
}

fn limit(max: usize) -> Value {
    Value::Integer(i64::try_from(max).unwrap_or(i64::MAX))
}

fn query(
    db: &Connection,
    sql: &str,
    params: &[Value],
    mut each: impl FnMut(&Row<'_>) -> bool,
) -> rusqlite::Result<()> {
    let mut statement = db.prepare(sql)?;
    let columns = statement.column_count();
    let mut rows = statement.query(rusqlite::params_from_iter(params))?;
    while let Some(row) = rows.next()? {
        for column in 0..columns {
            // Text that is not UTF-8 is a damaged ledger, not an absent value.
            if let ValueRef::Text(text) = row.get_ref(column)? {
                std::str::from_utf8(text)
                    .map_err(|error| rusqlite::Error::Utf8Error(column, error))?;
            }
        }
        if !each(&Row(row)) {
            break;
        }
    }
    Ok(())
}

/// A row of an events query.
fn event_row(row: &Row<'_>) -> EventRow {
    EventRow {
        id: row.number(0).unwrap_or(0),
        ts: row.required_text(1),
        session_id: row.required_text(2),
        kind: row.required_text(KIND),
        tool: row.text(4),
        path: row.text(PATH),
        path_key: row.text(6),
        repo: row.text(7),
        checkout: row.text(CHECKOUT),
        is_main_checkout: row.number(9) == Some(1),
        branch: row.text(10),
        intent: row.text(11),
    }
}

/// The columns `NOTICES_SQL` and `AGENT_MESSAGES_SQL` both start with.
fn notice_row(row: &Row<'_>) -> NoticeRow {
    NoticeRow {
        id: row.number(0).unwrap_or(0),
        ts: row.required_text(1),
        to_session: row.required_text(2),
        from_session: row.text(3),
        rel_key: row.text(4),
        content: row.required_text(5),
        delivered: row.number(6).unwrap_or(0),
        ..NoticeRow::default()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::alloc_probe::heap_of;

    /// `count` commands stamped now, in a ledger with no index of its own.
    fn recent_fixture(name: &str, count: usize) -> (PathBuf, PathBuf) {
        let (dir, file) = events_fixture(name, 1);
        let db = Connection::open(&file).unwrap();
        db.execute_batch(&format!(
            "DELETE FROM events; WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {count}) \
             INSERT INTO events (id, ts, session_id, kind, intent) \
             SELECT i, datetime('now', 'localtime'), 's1', 'bash', 'an intent' FROM n;"
        ))
        .unwrap();
        (dir, file)
    }

    fn add_event(file: &Path, id: i64, minutes_ago: i64) {
        Connection::open(file)
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO events (id, ts, session_id, kind, is_main_checkout, checkout) VALUES \
                 ({id}, datetime('now', 'localtime', '-{minutes_ago} minutes'), 's1', 'edit', 1, 'C:/r')"
            ))
            .unwrap();
    }

    fn an_hour_ago() -> String {
        format_time(now_ms() - 60 * 60_000)
    }

    /// TC-IO-01: a poll must not sort the table into a temporary file, nor read it whole.
    #[test]
    fn event_queries_should_walk_the_row_ids_and_never_sort() {
        let (dir, file) = recent_fixture("events-plan", 10);
        let db = Connection::open(&file).unwrap();
        for sql in [EVENTS_BACK_SQL, EVENTS_NEW_SQL, EVENTS_LAST_SQL] {
            let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let nulls = vec![Value::Null; statement.parameter_count()];
            let plan: Vec<String> = statement
                .query_map(rusqlite::params_from_iter(nulls), |row| row.get(3))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert!(
                plan.iter()
                    .all(|step| !step.contains("TEMP B-TREE") && !step.starts_with("SCAN")),
                "{sql}: {plan:?}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// TC-IO-02: a second read builds only what was written since the first.
    #[test]
    fn the_next_read_should_build_only_the_new_events() {
        let (dir, file) = recent_fixture("events-tail", 2_000);
        let mut source = Source::new(file.clone());
        assert_eq!(source.event_rows(&an_hour_ago()).len(), 2_000);
        add_event(&file, 2_001, 0);
        let since = an_hour_ago();
        let (rows, allocated, _) = heap_of(|| source.event_rows(&since));
        assert_eq!((rows.len(), rows.last().unwrap().id), (2_001, 2_001));
        assert!(allocated < 40_000, "{allocated}");
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_late_event_should_sort_into_its_place_and_an_old_one_stay_out() {
        let (dir, file) = recent_fixture("events-late", 3);
        let mut source = Source::new(file.clone());
        source.event_rows(&an_hour_ago());
        add_event(&file, 4, 30);
        add_event(&file, 5, 90);
        let ids: Vec<i64> = source
            .event_rows(&an_hour_ago())
            .iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, [4, 1, 2, 3]);
        let writes: Vec<i64> = source
            .main_write_rows(&an_hour_ago())
            .iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(writes, [4]);
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A ledger started over has lower row ids than the rows already held.
    #[test]
    fn a_ledger_written_anew_should_be_read_anew() {
        let (dir, file) = recent_fixture("events-anew", 50);
        let mut source = Source::new(file.clone());
        source.event_rows(&an_hour_ago());
        Connection::open(&file)
            .unwrap()
            .execute_batch("DELETE FROM events")
            .unwrap();
        add_event(&file, 1, 0);
        assert_eq!(source.event_rows(&an_hour_ago()).len(), 1);
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `count` events, one a second: every tenth is an edit in `C:/other`, the rest are commands.
    fn events_fixture(name: &str, count: usize) -> (PathBuf, PathBuf) {
        let (dir, file) = fixture(name);
        let db = Connection::open(&file).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE events (id INTEGER PRIMARY KEY, ts TEXT, session_id TEXT, kind TEXT, tool TEXT, \
             path TEXT, path_key TEXT, repo TEXT, checkout TEXT, is_main_checkout INTEGER, branch TEXT, intent TEXT); \
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {count}) \
             INSERT INTO events SELECT i, printf('2026-01-01 %06d', i), 'session-1', \
             iif(i % 10 = 0, 'edit', 'bash'), 'Edit', iif(i % 10 = 0, 'C:/other/a.rs', NULL), \
             NULL, 'C:/repo', 'C:/other', 0, 'main', 'an intent' FROM n;"
        ))
        .unwrap();
        (dir, file)
    }

    /// TC-RAM-DB-01: rows are read into their structs; a named cell per column first took
    /// several times the rows' own room (408 MB for the 200,000 events of a diff).
    #[test]
    fn event_rows_should_allocate_little_more_than_the_rows_they_return() {
        let (dir, file) = events_fixture("events-direct", 2_000);
        let mut source = Source::new(file);
        let (rows, allocated, held) = heap_of(|| source.event_rows("2000-01-01 00:00:00"));
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(rows.len(), 2_000);
        assert!(allocated * 2 < held * 5, "{allocated} for {held}");
    }

    /// TC-RAM-DB-02: a diff's authors come from the edits of one checkout, so only those are built.
    #[test]
    fn checkout_edits_should_build_only_the_edits_of_the_checkout() {
        let (dir, file) = events_fixture("events-edits", 3_000);
        let db = Connection::open(&file).unwrap();
        db.execute_batch(
            "INSERT INTO events (id, ts, session_id, kind, path, checkout) VALUES \
             (9001, '2026-01-02 1', 's1', 'write', 'C:/App/a.rs', 'c:\\app\\'), \
             (9002, '2026-01-02 2', 's2', 'edit', 'C:/App/b.rs', NULL), \
             (9003, '2026-01-02 3', 's3', 'edit', NULL, 'C:/App'), \
             (9004, '2026-01-02 4', 's4', 'bash', 'C:/App/c.rs', 'C:/App'), \
             (9005, '1999-01-02 5', 's5', 'edit', 'C:/App/d.rs', 'C:/App');",
        )
        .unwrap();
        drop(db);
        let mut source = Source::new(file);
        let (rows, allocated, _) =
            heap_of(|| source.checkout_edits("2000-01-01 00:00:00", "C:/App"));
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
        assert_eq!(ids, [9001, 9002]);
        assert!(allocated < 150_000, "{allocated}");
    }

    /// The ledger is written by other tools: a value of another type counts as absent.
    #[test]
    fn a_column_of_another_type_should_count_as_absent() {
        let (dir, file) = fixture("loose-types");
        let db = Connection::open(&file).unwrap();
        db.execute_batch(
            "DELETE FROM sessions; INSERT INTO sessions (session_id, pid, cwd, state) \
             VALUES (x'00ff', 7.9, x'01', 'idle');",
        )
        .unwrap();
        drop(db);
        let mut source = Source::new(file);
        let rows = source.session_rows();
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        let row = &rows[0];
        assert_eq!(
            (
                row.session_id.as_str(),
                row.pid,
                row.cwd.as_deref(),
                row.state.as_deref()
            ),
            ("", Some(7), None, Some("idle"))
        );
    }

    /// Text that is not UTF-8 is a damaged ledger: the whole read fails, as it did with named cells.
    #[test]
    fn text_that_is_not_utf_8_should_make_the_ledger_unreadable() {
        let (dir, file) = fixture("bad-text");
        let db = Connection::open(&file).unwrap();
        db.execute_batch("UPDATE sessions SET cwd = CAST(x'41ff' AS TEXT)")
            .unwrap();
        drop(db);
        let mut source = Source::new(file);
        let rows = source.session_rows().len();
        let state = source.status().state;
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!((rows, state), (0, LedgerDatabaseStatusState::Unreadable));
    }

    fn fixture(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pa-ledger-db-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("activity.db");
        let _ = std::fs::remove_file(&file);
        let db = Connection::open(&file).unwrap();
        db.execute_batch(
            "CREATE TABLE sessions (session_id TEXT, pid INTEGER, cwd TEXT, agent_kind TEXT, agent_name TEXT, \
             parent_id TEXT, session_file TEXT, started_at TEXT, last_seen TEXT, ended_at TEXT, state TEXT, heartbeat TEXT); \
             INSERT INTO sessions (session_id, pid, state) VALUES ('s1', 42, 'idle');",
        )
        .unwrap();
        drop(db);
        (dir, file)
    }

    #[test]
    fn a_missing_database_should_be_reported_and_never_created() {
        let file = std::env::temp_dir()
            .join("pa-ledger-db-missing")
            .join("activity.db");
        let mut source = Source::new(file.clone());
        assert!(source.session_rows().is_empty());
        assert_eq!(source.status().state, LedgerDatabaseStatusState::Missing);
        assert!(!file.exists());
    }

    #[test]
    fn session_rows_should_read_the_columns() {
        let (dir, file) = fixture("sessions");
        let mut source = Source::new(file);
        let rows = source.session_rows();
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!((rows[0].session_id.as_str(), rows[0].pid), ("s1", Some(42)));
    }

    fn add_session(file: &Path, id: &str, last_seen: &str, ended_at: Option<&str>) {
        Connection::open(file)
            .unwrap()
            .execute(
                "INSERT INTO sessions (session_id, last_seen, ended_at) VALUES (?1, ?2, ?3)",
                (id, last_seen, ended_at),
            )
            .unwrap();
    }

    #[test]
    fn sessions_asked_again_at_once_should_come_from_the_last_read() {
        let (dir, file) = fixture("sessions-held");
        let mut source = Source::new(file.clone());
        source.session_rows();
        add_session(&file, "s2", "2026-01-02 00:00:00", None);
        let again = source.session_rows().len();
        let fresh = source.fresh_session_rows().len();
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!((again, fresh), (1, 2));
    }

    #[test]
    fn session_rows_should_put_open_sessions_first_and_the_newest_before_the_rest() {
        let (dir, file) = fixture("sessions-order");
        add_session(
            &file,
            "old",
            "2026-01-01 00:00:00",
            Some("2026-01-01 00:00:00"),
        );
        add_session(
            &file,
            "new",
            "2026-01-03 00:00:00",
            Some("2026-01-03 00:00:00"),
        );
        add_session(&file, "open", "2026-01-02 00:00:00", None);
        let mut source = Source::new(file);
        let rows = source.session_rows();
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        let ids: Vec<&str> = rows.iter().map(|row| row.session_id.as_str()).collect();
        assert_eq!(ids, ["open", "s1", "new", "old"]);
    }

    #[test]
    fn a_missing_table_should_make_the_database_unreadable() {
        let (dir, file) = fixture("unreadable");
        let mut source = Source::new(file);
        let rows = source.event_rows("2000-01-01 00:00:00");
        let state = source.status().state;
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(rows.is_empty() && state == LedgerDatabaseStatusState::Unreadable);
    }

    #[test]
    fn event_rows_should_keep_the_newest_event_when_a_day_has_more_than_rows_max() {
        let (dir, file) = fixture("events-cap");
        let db = Connection::open(&file).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE events (id INTEGER PRIMARY KEY, ts TEXT, session_id TEXT, kind TEXT, tool TEXT, \
             path TEXT, path_key TEXT, repo TEXT, checkout TEXT, is_main_checkout INTEGER, branch TEXT, intent TEXT); \
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {}) \
             INSERT INTO events (id, ts, session_id, kind) \
             SELECT i, printf('2026-01-01 %06d', i), 's1', 'edit' FROM n;",
            ROWS_MAX + 1
        ))
        .unwrap();
        drop(db);
        let mut source = Source::new(file);
        let rows = source.event_rows("2000-01-01 00:00:00");
        drop(source);
        std::fs::remove_dir_all(dir).unwrap();
        let ids = (
            rows.first().map(|row| row.id),
            rows.last().map(|row| row.id),
        );
        assert_eq!(ids, (Some(2), Some(i64::try_from(ROWS_MAX).unwrap() + 1)));
    }

    /// TC-IO-09: a read that broke in the middle is read again, not taken for the whole day.
    #[test]
    fn a_read_that_broke_should_not_be_held_as_complete() {
        let (dir, file) = fixture("events-broke");
        let db = Connection::open(&file).unwrap();
        db.execute_batch(
            "CREATE TABLE raw (id INTEGER PRIMARY KEY, ts TEXT, bad INTEGER); \
             CREATE VIEW events AS SELECT id, ts, 's1' AS session_id, 'bash' AS kind, NULL AS tool, \
             NULL AS path, NULL AS path_key, NULL AS repo, NULL AS checkout, 0 AS is_main_checkout, \
             NULL AS branch, CASE WHEN bad THEN json('{') ELSE 'x' END AS intent FROM raw; \
             INSERT INTO raw VALUES (1, datetime('now','localtime'), 1), (2, datetime('now','localtime'), 0);",
        )
        .unwrap();
        let mut source = Source::new(file);
        assert!(source.event_rows(&an_hour_ago()).len() < 2);
        db.execute_batch("UPDATE raw SET bad = 0").unwrap();
        assert_eq!(source.event_rows(&an_hour_ago()).len(), 2);
        drop((source, db));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
