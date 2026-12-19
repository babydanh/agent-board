//! Port of `isArchivedWorkItem` (and `workItemArchivedAt`, which it needs) from
//! `server/src/library/storageHelpers.ts` (tests: the archive case of
//! `server/__tests__/libraryStorage.test.ts`, ported in `archive_tests.rs`): a finished item leaves
//! the board for the library seven days after it ended, unless it was restored since.

use super::js::parse_date;

/// How long a finished work item stays on the board before the library archives it.
pub const LIBRARY_WORK_ITEM_ARCHIVE_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The fields of a work item the archive rule reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchivableWorkItem<'a> {
    /// The item's status (`done`, `failed` and `dismissed` count as ended).
    pub status: &'a str,
    /// When the item last changed.
    pub updated_at: &'a str,
    /// When it was last restored to the board, if ever.
    pub restored_at: Option<&'a str>,
}

/// When the item ended, in epoch ms, or `None` when it has not ended, its date cannot be read, or
/// it was restored at or after that time.
#[must_use]
pub fn work_item_archived_at(item: &ArchivableWorkItem<'_>) -> Option<i64> {
    if !matches!(item.status, "done" | "failed" | "dismissed") {
        return None;
    }
    let ended_at = parse_date(item.updated_at)?;
    match item.restored_at.and_then(parse_date) {
        Some(restored_at) if restored_at >= ended_at => None,
        _ => Some(ended_at),
    }
}

/// Whether the item ended more than `LIBRARY_WORK_ITEM_ARCHIVE_AGE_MS` before `now_ms`.
#[must_use]
pub fn is_archived_work_item(item: &ArchivableWorkItem<'_>, now_ms: i64) -> bool {
    work_item_archived_at(item)
        .is_some_and(|ended_at| ended_at < now_ms - LIBRARY_WORK_ITEM_ARCHIVE_AGE_MS)
}
