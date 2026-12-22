//! Port of `server/src/company/workItems/workItemStore.ts` and the naming rules of
//! `server/src/company/durableJsonFile.ts` (tests: `server/__tests__/workItemStore.test.ts`, ported in
//! `store_tests.rs`): which file holds a folder's work items, how its text is read and written,
//! and the names the durable write and the move-aside use. The file I/O itself is the service's.

use serde_json::Value;

use super::js::to_iso_string;
use super::model::{
    ParsedWorkItems, WorkItemsFile, parse_work_items_file, serialize_work_items_file,
};

/// The file a folder's work items live in, inside the folder's company directory.
pub const WORK_ITEMS_FILE_NAME: &str = "work-items.json";

/// Parses the file's text; `None` means the file does not exist. Text that is not JSON is
/// corrupt, as Node hands the raw string to the parser when `JSON.parse` throws.
#[must_use]
pub fn parse_work_items_text(text: Option<&str>) -> ParsedWorkItems {
    let Some(text) = text else {
        return parse_work_items_file(None);
    };
    match serde_json::from_str::<Value>(text) {
        Ok(raw) => parse_work_items_file(Some(&raw)),
        Err(_) => parse_work_items_file(Some(&Value::String(text.to_owned()))),
    }
}

/// The text a save writes: `JSON.stringify(file, null, 2)`, with no trailing newline.
#[must_use]
pub fn work_items_file_text(file: &WorkItemsFile) -> String {
    serialize_work_items_file(file)
}

/// The temp file a save writes and syncs before renaming it over the real one.
#[must_use]
pub fn temp_file_name(file_name: &str) -> String {
    format!("{file_name}.tmp")
}

/// The dated name an unusable file is moved to, so the next save cannot overwrite it.
#[must_use]
pub fn corrupt_file_name(file_name: &str, now_ms: i64) -> String {
    let stamp = to_iso_string(now_ms).replace([':', '.'], "-");
    let base = file_name.strip_suffix(".json").unwrap_or(file_name);
    format!("{base}.corrupt-{stamp}.json")
}
