//! Read-only access to the activity ledger (`ledgerDb.ts`). omp writes it
//! while the board reads, so each query is one short read-only statement; a
//! failed read reports `unreadable` and closes the handle, and a missing file
//! is reported, never created.

use std::path::PathBuf;

use pa_protocol::messages::{LedgerDatabaseStatus, LedgerDatabaseStatusState, LedgerFileTouch};
use rusqlite::Connection;
use rusqlite::types::Value;

use super::constants::{
    AGENT_MESSAGES_MAX, FILE_HISTORY_MAX, MAIN_WRITES_MAX, NOTICES_MAX, PENDING_MAX,
    SQLITE_BUSY_TIMEOUT,
};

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
    last_seen, ended_at, state, heartbeat \
    FROM sessions ORDER BY (ended_at IS NULL) DESC, COALESCE(heartbeat, last_seen) DESC";
const EVENTS_SQL: &str = "SELECT id, ts, session_id, kind, tool, path, path_key, repo, checkout, is_main_checkout, \
    branch, intent FROM events WHERE ts >= ?1 ORDER BY ts DESC, id DESC LIMIT ?2";
const MAIN_WRITES_SQL: &str = "SELECT id, ts, session_id, kind, tool, path, path_key, repo, checkout, is_main_checkout, \
    branch, intent FROM events WHERE is_main_checkout = 1 AND kind IN ('edit', 'write') \
    AND ts >= ?1 ORDER BY ts DESC, id DESC LIMIT ?2";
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

/// One row as named columns, read loosely: a column of another type counts as absent.
struct Row(Vec<(String, Value)>);

impl Row {
    fn value(&self, name: &str) -> Option<&Value> {
        self.0
            .iter()
            .find(|(column, _)| column == name)
            .map(|(_, value)| value)
    }

    fn text(&self, name: &str) -> Option<String> {
        match self.value(name) {
            Some(Value::Text(text)) => Some(text.clone()),
            _ => None,
        }
    }

    fn required_text(&self, name: &str) -> String {
        self.text(name).unwrap_or_default()
    }

    fn number(&self, name: &str) -> Option<i64> {
        match self.value(name) {
            Some(Value::Integer(value)) => Some(*value),
            #[expect(
                clippy::cast_possible_truncation,
                reason = "ledger counts and ids are whole numbers"
            )]
            Some(Value::Real(value)) => Some(*value as i64),
            _ => None,
        }
    }
}

/// The read-only ledger source; opened on first use, reopened after a failed read.
pub(crate) struct Source {
    path: PathBuf,
    db: Option<Connection>,
    status: LedgerDatabaseStatus,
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
        }
    }

    pub(crate) fn status(&self) -> LedgerDatabaseStatus {
        self.status.clone()
    }

    pub(crate) fn session_rows(&mut self) -> Vec<SessionRow> {
        self.read(SESSIONS_SQL, &[])
            .into_iter()
            .map(|row| SessionRow {
                session_id: row.required_text("session_id"),
                pid: row.number("pid"),
                cwd: row.text("cwd"),
                agent_kind: row.text("agent_kind"),
                agent_name: row.text("agent_name"),
                parent_id: row.text("parent_id"),
                session_file: row.text("session_file"),
                started_at: row.text("started_at"),
                last_seen: row.text("last_seen"),
                ended_at: row.text("ended_at"),
                state: row.text("state"),
                heartbeat: row.text("heartbeat"),
            })
            .collect()
    }

    /// The newest `ROWS_MAX` events since `since`, oldest first: a busy day drops its oldest rows, never its newest.
    pub(crate) fn event_rows(&mut self, since: &str) -> Vec<EventRow> {
        self.read(
            EVENTS_SQL,
            &[Value::Text(since.to_owned()), limit(ROWS_MAX)],
        )
        .iter()
        .rev()
        .map(event_row)
        .collect()
    }

    pub(crate) fn main_write_rows(&mut self, since: &str) -> Vec<EventRow> {
        self.read(
            MAIN_WRITES_SQL,
            &[Value::Text(since.to_owned()), limit(MAIN_WRITES_MAX)],
        )
        .iter()
        .map(event_row)
        .collect()
    }

    pub(crate) fn pending_rows(&mut self) -> Vec<PendingRow> {
        self.read(PENDING_SQL, &[limit(PENDING_MAX)])
            .into_iter()
            .map(|row| PendingRow {
                checkout: row.required_text("checkout"),
                session_id: row.text("session_id"),
                branch: row.text("branch"),
                dirty: row.number("dirty").unwrap_or(0),
                unpushed: row.number("unpushed").unwrap_or(0),
                not_in_main: row.number("not_in_main").unwrap_or(0),
                has_remote: row.number("has_remote").unwrap_or(0) != 0,
                ts: row.required_text("ts"),
            })
            .collect()
    }

    pub(crate) fn notice_rows(&mut self) -> Vec<NoticeRow> {
        self.read(NOTICES_SQL, &[limit(NOTICES_MAX)])
            .iter()
            .map(notice_row)
            .collect()
    }

    pub(crate) fn agent_message_rows(&mut self, since: &str) -> Vec<NoticeRow> {
        self.read(
            AGENT_MESSAGES_SQL,
            &[Value::Text(since.to_owned()), limit(AGENT_MESSAGES_MAX)],
        )
        .iter()
        .map(|row| NoticeRow {
            from_kind: row.text("from_kind"),
            from_cwd: row.text("from_cwd"),
            to_kind: row.text("to_kind"),
            to_cwd: row.text("to_cwd"),
            ..notice_row(row)
        })
        .collect()
    }

    pub(crate) fn file_history(&mut self, path_key: &str, since: &str) -> Vec<LedgerFileTouch> {
        let params = [
            Value::Text(path_key.to_owned()),
            Value::Text(since.to_owned()),
            limit(FILE_HISTORY_MAX),
        ];
        self.read(FILE_HISTORY_SQL, &params)
            .into_iter()
            .map(|row| LedgerFileTouch {
                ts: row.required_text("ts"),
                session_id: row.required_text("session_id"),
                agent_kind: row.text("agent_kind"),
                agent_name: row.text("agent_name"),
                branch: row.text("branch"),
                checkout: row.text("checkout"),
                tool: row.text("tool"),
                intent: row.text("intent"),
            })
            .collect()
    }

    /// Runs one query; a failure closes the handle so the next call reopens it.
    fn read(&mut self, sql: &str, params: &[Value]) -> Vec<Row> {
        if !self.connect() {
            return Vec::new();
        }
        let Some(db) = self.db.as_ref() else {
            return Vec::new();
        };
        match query(db, sql, params) {
            Ok(rows) => {
                self.status = status(LedgerDatabaseStatusState::Ok, None);
                rows
            }
            Err(error) => {
                self.db = None;
                self.status = status(
                    LedgerDatabaseStatusState::Unreadable,
                    Some(error.to_string()),
                );
                Vec::new()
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

fn limit(max: usize) -> Value {
    Value::Integer(i64::try_from(max).unwrap_or(i64::MAX))
}

fn query(db: &Connection, sql: &str, params: &[Value]) -> rusqlite::Result<Vec<Row>> {
    let mut statement = db.prepare(sql)?;
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let mut rows = statement.query(rusqlite::params_from_iter(params))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        if out.len() >= ROWS_MAX {
            break;
        }
        let mut columns = Vec::with_capacity(names.len());
        for (index, name) in names.iter().enumerate() {
            columns.push((name.clone(), row.get::<_, Value>(index)?));
        }
        out.push(Row(columns));
    }
    Ok(out)
}

fn event_row(row: &Row) -> EventRow {
    EventRow {
        id: row.number("id").unwrap_or(0),
        ts: row.required_text("ts"),
        session_id: row.required_text("session_id"),
        kind: row.required_text("kind"),
        tool: row.text("tool"),
        path: row.text("path"),
        path_key: row.text("path_key"),
        repo: row.text("repo"),
        checkout: row.text("checkout"),
        is_main_checkout: row.number("is_main_checkout") == Some(1),
        branch: row.text("branch"),
        intent: row.text("intent"),
    }
}

fn notice_row(row: &Row) -> NoticeRow {
    NoticeRow {
        id: row.number("id").unwrap_or(0),
        ts: row.required_text("ts"),
        to_session: row.required_text("to_session"),
        from_session: row.text("from_session"),
        rel_key: row.text("rel_key"),
        content: row.required_text("content"),
        delivered: row.number("delivered").unwrap_or(0),
        ..NoticeRow::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
