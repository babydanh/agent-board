//! Ports `server/__tests__/workItemStore.test.ts`: the file name and the parse/serialize procedure.
//! The durable write and the move aside are the service's; their names are pinned here.

use super::model::{empty_work_items_file, parse_work_items_file};
use super::store::{
    WORK_ITEMS_FILE_NAME, corrupt_file_name, parse_work_items_text, temp_file_name,
    work_items_file_text,
};

// workItemStore.test.ts > WorkItemFileStore > loads an empty folder when no file exists yet
#[test]
fn loads_an_empty_folder_when_no_file_exists() {
    let parsed = parse_work_items_text(None);
    assert!(!parsed.corrupt);
    assert_eq!(parsed.file, empty_work_items_file());
}

// workItemStore.test.ts > WorkItemFileStore > reads back exactly what it saved
#[test]
fn reads_back_exactly_what_it_saved() {
    let mut file = empty_work_items_file();
    file.revision = 4;
    file.next_sequence = 2;
    let text = work_items_file_text(&file);
    assert_eq!(WORK_ITEMS_FILE_NAME, "work-items.json");
    assert_eq!(parse_work_items_text(Some(&text)).file, file);
}

// workItemStore.test.ts > WorkItemFileStore > moves an unreadable file aside and loads an empty folder
#[test]
fn reads_an_unreadable_file_as_corrupt_and_names_where_it_goes() {
    let parsed = parse_work_items_text(Some("{ not json"));
    assert!(parsed.corrupt);
    assert_eq!(parsed.file, empty_work_items_file());
    // DurableJsonFile: the dated name the file is moved to, and the temp file of a save.
    assert_eq!(
        corrupt_file_name(WORK_ITEMS_FILE_NAME, 1_777_622_400_123),
        "work-items.corrupt-2026-05-01T08-00-00-123Z.json"
    );
    assert_eq!(temp_file_name(WORK_ITEMS_FILE_NAME), "work-items.json.tmp");
}

// Extra: the text a save writes is JSON.stringify(file, null, 2) and parses as the same file.
#[test]
fn writes_two_space_json_that_parses_back() {
    let text = work_items_file_text(&empty_work_items_file());
    assert!(text.starts_with(
        "{\n  \"version\": 1,\n  \"revision\": 0,\n  \"nextSequence\": 0,\n  \"items\": [],"
    ));
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        parse_work_items_file(Some(&value)).file,
        empty_work_items_file()
    );
}
