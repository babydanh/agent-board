//! Ports the `isArchivedWorkItem` part of `server/__tests__/libraryStorage.test.ts`
//! ("archives finished items only after seven days and honors restoration").

use super::archive::{
    ArchivableWorkItem, LIBRARY_WORK_ITEM_ARCHIVE_AGE_MS, is_archived_work_item,
    work_item_archived_at,
};
use super::js::{parse_date, to_iso_string};

fn now() -> i64 {
    parse_date("2026-10-20T12:00:00.000Z").unwrap()
}

// libraryStorage.test.ts > library storage helpers > archives finished items only after seven days and honors restoration
#[test]
fn archives_finished_items_only_after_seven_days_and_honors_restoration() {
    let old = to_iso_string(now() - LIBRARY_WORK_ITEM_ARCHIVE_AGE_MS - 1);
    let item = ArchivableWorkItem {
        status: "done",
        updated_at: &old,
        restored_at: None,
    };
    assert!(is_archived_work_item(&item, now()));
    assert!(!is_archived_work_item(
        &ArchivableWorkItem {
            status: "running",
            ..item
        },
        now()
    ));
    let edge = to_iso_string(now() - LIBRARY_WORK_ITEM_ARCHIVE_AGE_MS);
    assert!(!is_archived_work_item(
        &ArchivableWorkItem {
            updated_at: &edge,
            ..item
        },
        now()
    ));
    let restored = to_iso_string(now());
    assert!(!is_archived_work_item(
        &ArchivableWorkItem {
            restored_at: Some(&restored),
            ..item
        },
        now()
    ));
}

// Extra (no Node test): dismissed counts as ended, and an unreadable date never archives.
#[test]
fn reads_dismissed_as_ended_and_bad_dates_as_not_archived() {
    let item = ArchivableWorkItem {
        status: "dismissed",
        updated_at: "2026-01-01T00:00:00.000Z",
        restored_at: Some("bad"),
    };
    assert_eq!(
        work_item_archived_at(&item),
        parse_date("2026-01-01T00:00:00.000Z")
    );
    assert_eq!(
        work_item_archived_at(&ArchivableWorkItem {
            updated_at: "x",
            ..item
        }),
        None
    );
}
