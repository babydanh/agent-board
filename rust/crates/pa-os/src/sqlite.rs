//! Read-only `SQLite` access: a service reads databases other programs write
//! (omp's `activity.db`) and must never change or create them.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

/// Opens the database at `path` read-only: a missing file is an error, never a
/// new database, and every write fails. Waits up to `busy_timeout` for a
/// writer's lock.
///
/// # Errors
/// When the file is missing, is not a database, or cannot be opened.
pub fn open_read_only(path: &Path, busy_timeout: Duration) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(busy_timeout)?;
    // A second guard: even a statement that would write to a temp table is refused.
    db.pragma_update(None, "query_only", true)?;
    Ok(db)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn fixture() -> (std::path::PathBuf, std::path::PathBuf) {
        // The clock alone can repeat for two tests of one process: it steps coarsely.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pa-os-sqlite-{}-{}-{}",
            std::process::id(),
            rand_suffix(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("activity.db");
        let db = Connection::open(&file).unwrap();
        db.execute_batch("CREATE TABLE notices (id INTEGER PRIMARY KEY, content TEXT); INSERT INTO notices VALUES (1, 'hi');")
            .unwrap();
        drop(db);
        (dir, file)
    }

    fn rand_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    /// TC-SQLITE-RO-01: a write through the read-only handle fails and changes nothing.
    #[test]
    fn a_write_through_the_read_only_handle_should_fail() {
        let (dir, file) = fixture();
        let db = open_read_only(&file, Duration::from_millis(100)).unwrap();
        assert!(
            db.execute("INSERT INTO notices VALUES (2, 'x')", [])
                .is_err()
        );
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM notices", [], |row| row.get(0))
            .unwrap();
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn a_missing_file_should_not_be_created() {
        let dir = std::env::temp_dir().join(format!("pa-os-sqlite-missing-{}", rand_suffix()));
        let file = dir.join("activity.db");
        assert!(open_read_only(&file, Duration::from_millis(100)).is_err());
        assert!(!file.exists());
    }

    #[test]
    fn a_read_through_the_read_only_handle_should_see_the_rows() {
        let (dir, file) = fixture();
        let db = open_read_only(&file, Duration::from_millis(100)).unwrap();
        let content: String = db
            .query_row("SELECT content FROM notices WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(content, "hi");
    }
}
