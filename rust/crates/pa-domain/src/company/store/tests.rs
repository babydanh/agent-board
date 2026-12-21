#![expect(
    clippy::disallowed_methods,
    reason = "tests set up and inspect real files through std::fs"
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::std_fs::StdFs;
use super::*;
use crate::company::engine::IdSource;
use crate::company::state::CompanyEvent;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A temp home removed on drop, so tests stay parallel and never touch the real home.
pub(crate) struct TempHome(pub PathBuf);

impl TempHome {
    pub(crate) fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pa-domain-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("workspace")).unwrap();
        // Hosts hand the core canonical roots (Node realpaths the workspace); a runner's TEMP may
        // be an 8.3 short path (C:\Users\RUNNER~1\...), so the scratch root is canonical too.
        Self(StdFs.canonicalize(&dir).unwrap())
    }
    pub(crate) fn workspace(&self) -> String {
        self.0.join("workspace").to_string_lossy().into_owned()
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// UUID-shaped ids in order, the fixed id source of the store tests and fixtures.
#[derive(Debug, Default)]
pub(crate) struct SeqIds(u64);

impl IdSource for SeqIds {
    fn next_id(&mut self) -> String {
        self.0 += 1;
        format!("00000000-0000-4000-8000-{:012}", self.0)
    }
}

/// Always the same id.
struct FixedId(&'static str);

impl IdSource for FixedId {
    fn next_id(&mut self) -> String {
        self.0.to_owned()
    }
}

pub(crate) fn counters_event(sequence: i64, base_revision: i64, session: i64) -> CompanyEvent {
    serde_json::from_value(serde_json::json!({
        "id": format!("00000000-0000-4000-8000-{sequence:012}"),
        "sequence": sequence,
        "at": "2026-12-19T00:00:00.000Z",
        "baseRevision": base_revision,
        "changes": [{"entity": "counters", "op": "put", "id": "counters",
                     "value": {"session": session, "task": 0, "contract": 0}}]
    }))
    .unwrap()
}

fn open(home: &TempHome) -> CompanyStore<StdFs, SeqIds> {
    CompanyStore::open(StdFs, SeqIds::default(), &home.0, &home.workspace(), None).unwrap()
}

fn journal(store: &CompanyStore<StdFs, SeqIds>) -> PathBuf {
    store.namespace_dir().join(COMPANY_JOURNAL_FILE)
}

// Node: "replays committed events after reopening the same workspace store"
#[test]
fn replays_committed_events_after_reopening() {
    let home = TempHome::new("store");
    let mut first = open(&home);
    first.load().unwrap();
    first.commit(&counters_event(1, 0, 1)).unwrap();
    let mut reopened = open(&home);
    let state = reopened.load().unwrap();
    assert_eq!((state.revision, state.counters.session), (1, 1));
}

// Node: "atomically replaces the persisted snapshot after each committed event"
#[test]
fn snapshot_is_replaced_after_each_commit_and_no_temp_file_stays() {
    let home = TempHome::new("store");
    let mut store = open(&home);
    store.load().unwrap();
    store.commit(&counters_event(1, 0, 1)).unwrap();
    store.commit(&counters_event(2, 1, 2)).unwrap();
    let snapshot = store.namespace_dir().join(COMPANY_STATE_FILE);
    let persisted: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&snapshot).unwrap()).unwrap();
    assert_eq!(
        (
            persisted["revision"].as_i64(),
            persisted["counters"]["session"].as_i64()
        ),
        (Some(2), Some(2))
    );
    let leftovers: Vec<_> = std::fs::read_dir(store.namespace_dir())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains("tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn commit_at_a_stale_base_is_a_revision_conflict() {
    let home = TempHome::new("store");
    let mut store = open(&home);
    store.load().unwrap();
    store.commit(&counters_event(1, 0, 1)).unwrap();
    let err = store.commit(&counters_event(2, 0, 2)).unwrap_err();
    assert_eq!(err.code, "company_revision_conflict");
}

// Node: "pages artifacts by raw-byte offset without losing UTF-8 bytes"
#[test]
fn artifacts_page_by_raw_byte_offset() {
    let home = TempHome::new("store");
    let mut store = open(&home);
    let content: Vec<u8> = (0..70_000u32)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    let id = store
        .write_artifact(&content, "application/octet-stream")
        .unwrap();
    let first = store.read_artifact(&id, 0.0, 65_536.0).unwrap();
    let first_bytes = BASE64.decode(&first.data_base64).unwrap();
    let second = store
        .read_artifact(
            &id,
            f64::from(
                u32::try_from(first.offset).unwrap() + u32::try_from(first_bytes.len()).unwrap(),
            ),
            65_536.0,
        )
        .unwrap();
    let mut joined = first_bytes;
    joined.extend(BASE64.decode(&second.data_base64).unwrap());
    assert_eq!(first.total_bytes, 70_000);
    assert!(!first.eof && second.eof);
    assert_eq!(joined, content);
}

#[test]
fn artifact_id_outside_the_uuid_pattern_is_refused() {
    let home = TempHome::new("store");
    let err = open(&home)
        .read_artifact("../config.json", 0.0, 64.0)
        .unwrap_err();
    assert_eq!(err.code, "invalid_artifact_id");
    assert!(!open(&home).has_artifact("../config.json"));
}

#[test]
fn artifact_page_size_follows_node_number_rules() {
    let home = TempHome::new("store");
    let mut store = open(&home);
    let id = store.write_artifact(b"abcdef", "text/plain").unwrap();
    // Math.floor(0) || PAGE: a zero limit means a full page; a negative one means 1 byte.
    assert_eq!(
        BASE64
            .decode(store.read_artifact(&id, 0.0, 0.0).unwrap().data_base64)
            .unwrap(),
        b"abcdef"
    );
    assert_eq!(
        BASE64
            .decode(store.read_artifact(&id, 0.0, -5.0).unwrap().data_base64)
            .unwrap(),
        b"a"
    );
    let page = store.read_artifact(&id, f64::NAN, 2.9).unwrap();
    assert_eq!((page.offset, page.content_type.as_str()), (0, "text/plain"));
    assert_eq!(BASE64.decode(page.data_base64).unwrap(), b"ab");
}

#[test]
fn unknown_artifact_is_not_found() {
    let home = TempHome::new("store");
    let err = open(&home)
        .read_artifact("123e4567-e89b-42d3-a456-426614174000", 0.0, 1.0)
        .unwrap_err();
    assert_eq!(err.code, "artifact_not_found");
}

// Node: "retains an incomplete final journal record as a readable recovery artifact"
#[test]
fn torn_final_record_becomes_a_recovery_artifact() {
    let home = TempHome::new("store");
    let mut first = open(&home);
    first.load().unwrap();
    first.commit(&counters_event(1, 0, 1)).unwrap();
    let interrupted = br#"{"id":"interrupted"#;
    let mut bytes = std::fs::read(journal(&first)).unwrap();
    bytes.extend_from_slice(interrupted);
    std::fs::write(journal(&first), bytes).unwrap();

    let mut recovered = open(&home);
    assert_eq!(recovered.load().unwrap().revision, 1);
    assert_eq!(recovered.recovery_artifact_ids().len(), 1);
    let page = recovered
        .read_artifact(&recovered.recovery_artifact_ids()[0].clone(), 0.0, 1024.0)
        .unwrap();
    assert_eq!(BASE64.decode(page.data_base64).unwrap(), interrupted);
    recovered.commit(&counters_event(2, 1, 2)).unwrap();
    assert_eq!(recovered.load().unwrap().revision, 2);
}

// Node: "refuses a malformed complete journal record without resetting committed state"
#[test]
fn malformed_complete_record_is_store_corrupt() {
    let home = TempHome::new("store");
    let mut first = open(&home);
    first.load().unwrap();
    first.commit(&counters_event(1, 0, 1)).unwrap();
    let mut bytes = std::fs::read(journal(&first)).unwrap();
    bytes.extend_from_slice(b"not-json\n");
    std::fs::write(journal(&first), &bytes).unwrap();
    let err = open(&home).load().unwrap_err();
    assert_eq!(err.code, "company_store_corrupt");
    assert_eq!(
        std::fs::read(journal(&first)).unwrap(),
        bytes,
        "never reset"
    );
}

#[test]
fn unreadable_snapshot_replays_the_journal() {
    let home = TempHome::new("store");
    let mut first = open(&home);
    first.load().unwrap();
    first.commit(&counters_event(1, 0, 1)).unwrap();
    std::fs::write(first.namespace_dir().join(COMPANY_STATE_FILE), b"{broken").unwrap();
    assert_eq!(open(&home).load().unwrap().counters.session, 1);
}

// Node: "rejects nonexistent and non-directory workspace roots"
#[test]
fn nonexistent_and_file_roots_are_invalid_workspaces() {
    let home = TempHome::new("store");
    let missing = home.0.join("missing").to_string_lossy().into_owned();
    assert_eq!(
        CompanyStore::open(StdFs, SeqIds::default(), &home.0, &missing, None)
            .unwrap_err()
            .code,
        "invalid_workspace"
    );
    let file = home.0.join("not-a-directory");
    std::fs::write(&file, b"x").unwrap();
    let err = CompanyStore::open(
        StdFs,
        SeqIds::default(),
        &home.0,
        &file.to_string_lossy(),
        None,
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_workspace");
    assert_eq!(
        CompanyStore::open(StdFs, SeqIds::default(), &home.0, "  ", None)
            .unwrap_err()
            .code,
        "invalid_workspace"
    );
}

#[test]
fn namespace_is_the_sha256_of_the_folded_key_under_the_home() {
    let home = TempHome::new("store");
    let store = open(&home);
    let expected = home
        .0
        .join(".pixel-agents")
        .join("company")
        .join(sha256_hex(store.workspace_key()));
    assert_eq!(store.namespace_dir(), expected.as_path());
    if cfg!(windows) {
        assert_eq!(store.workspace_key(), store.workspace_key().to_lowercase());
        assert!(!store.workspace_path().starts_with(r"\\?\"));
    }
}

#[test]
fn artifact_id_is_a_v4_uuid() {
    let home = TempHome::new("store");
    let id = open(&home).write_artifact(b"x", "text/plain").unwrap();
    assert!(is_artifact_id(&id), "{id}");
    assert_eq!(&id[14..15], "4");
}

#[test]
fn missing_model_roles_on_a_fresh_namespace_use_the_given_resolution() {
    let home = TempHome::new("store");
    let roles = crate::company::state::parse_host_model_roles_payload(r#"{"default":"p/m:low"}"#);
    let resolution = crate::company::state::resolve_company_model_roles(Some(&roles));
    let mut store = CompanyStore::open(
        StdFs,
        SeqIds::default(),
        &home.0,
        &home.workspace(),
        Some(resolution),
    )
    .unwrap();
    let state = store.load().unwrap();
    assert_eq!(state.settings.role_profiles["qa"].requested_model, "p/m");
}

#[allow(dead_code)]
fn _paths(_: &Path) {}
// TC-COMPANY-FILES-01: the Node side is server/__tests__/companyFilesInterop.test.ts.
const PROMPT_TEXT: &str = "Fixture prompt text: build the board in Rust.";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/company/store/fixtures")
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path, keep: &dyn Fn(&str) -> bool) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &to.join(&name), keep);
        } else if keep(&name) {
            std::fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

/// A store over a copy of a fixture namespace (only the files `keep` accepts).
fn open_fixture(
    home: &TempHome,
    fixture: &str,
    keep: &dyn Fn(&str) -> bool,
) -> CompanyStore<StdFs, SeqIds> {
    let workspace = canonicalize_workspace(&StdFs, &home.workspace()).unwrap();
    let dir = company_namespace_dir(&home.0, &workspace.key);
    copy_tree(&fixtures().join(fixture), &dir, keep);
    CompanyStore::open_dir(StdFs, SeqIds::default(), dir, workspace, None).unwrap()
}

#[test]
fn node_fixture_reads_the_same_from_the_snapshot_and_from_the_journal() {
    let home = TempHome::new("files");
    let from_snapshot = open_fixture(&home, "node-namespace", &|_| true)
        .load()
        .unwrap()
        .clone();
    let journal_only = open_fixture(&TempHome::new("files"), "node-namespace", &|name| {
        name != COMPANY_STATE_FILE
    })
    .load()
    .unwrap()
    .clone();
    assert_eq!(from_snapshot.revision, 6);
    assert_eq!(from_snapshot.sessions.keys().collect::<Vec<_>>(), ["s1"]);
    assert_eq!(
        from_snapshot.settings.workspace_path,
        "C:/fixture/workspace"
    );
    assert_eq!(from_snapshot.usage_index["s1"][0].cost_usd, Some(0.0425));
    assert_eq!(from_snapshot, journal_only);
}

#[test]
fn node_fixture_artifact_pages_in_rust() {
    let home = TempHome::new("files");
    let mut store = open_fixture(&home, "node-namespace", &|_| true);
    let state = store.load().unwrap().clone();
    let id = &state.prompts["p1"].raw_text_artifact_id;
    let page = store.read_artifact(id, 0.0, 1024.0).unwrap();
    assert_eq!(
        BASE64.decode(page.data_base64).unwrap(),
        PROMPT_TEXT.as_bytes()
    );
    assert_eq!((page.content_type.as_str(), page.eof), ("text/plain", true));
}

#[test]
fn rust_commits_on_top_of_the_node_journal() {
    let home = TempHome::new("files");
    let mut store = open_fixture(&home, "node-namespace", &|_| true);
    store.load().unwrap();
    store.commit(&counters_event(7, 6, 3)).unwrap();
    let mut reopened = open_fixture(&home, "node-namespace", &|_| false);
    assert_eq!(reopened.load().unwrap().revision, 7);
}

/// Re-commits the Node fixture's events with the Rust store and adds one Rust artifact; with
/// `PA_REGEN_COMPANY_FIXTURES=1` the result replaces `fixtures/rust-namespace/`, otherwise the
/// committed fixture must hold the same state Rust produces now.
#[test]
fn rust_fixture_is_what_the_rust_store_writes() {
    let home = TempHome::new("files");
    let mut store =
        CompanyStore::open(StdFs, SeqIds::default(), &home.0, &home.workspace(), None).unwrap();
    store.load().unwrap();
    let journal =
        std::fs::read_to_string(fixtures().join("node-namespace").join(COMPANY_JOURNAL_FILE))
            .unwrap();
    for line in journal.lines().filter(|l| !l.trim().is_empty()) {
        store.commit(&serde_json::from_str(line).unwrap()).unwrap();
    }
    let artifact = store
        .write_artifact(PROMPT_TEXT.as_bytes(), "text/plain")
        .unwrap();
    let target = fixtures().join("rust-namespace");
    if std::env::var_os("PA_REGEN_COMPANY_FIXTURES").is_some_and(|v| v == "1") {
        let _ = std::fs::remove_dir_all(&target);
        copy_tree(store.namespace_dir(), &target, &|_| true);
        std::fs::write(target.join("rust-artifact-id.txt"), format!("{artifact}\n")).unwrap();
    }
    let committed = open_fixture(&TempHome::new("files"), "rust-namespace", &|name| {
        name != "rust-artifact-id.txt"
    })
    .load()
    .unwrap()
    .clone();
    assert_eq!(&committed, store.state());
}

/// Valid JSON that does not fit the wire types (Node replays it with a bare `JSON.parse`): the
/// odd change is skipped and reported, the namespace stays open, and the snapshot Node trusts
/// is not rewritten while a skipped change exists.
#[test]
fn a_journal_change_off_the_wire_types_is_skipped_and_reported_not_store_corrupt() {
    let home = TempHome::new("store");
    let mut first = open(&home);
    first.load().unwrap();
    first.commit(&counters_event(1, 0, 1)).unwrap();
    let odd = r#"{"id":"00000000-0000-4000-8000-000000000002","sequence":2,"at":"2026-12-19T00:00:00.000Z","baseRevision":1,"nodeOnly":true,"changes":[{"entity":"counters","op":"put","id":"counters","value":{"session":5,"task":0,"contract":0,"extra":1}},{"entity":"widget","op":"put","id":"w1","value":{}},{"entity":"counters","op":"put","id":"counters","value":{"session":2,"task":0,"contract":0}}]}"#;
    let mut bytes = std::fs::read(journal(&first)).unwrap();
    bytes.extend_from_slice(odd.as_bytes());
    bytes.push(b'\n');
    std::fs::write(journal(&first), &bytes).unwrap();

    let mut reopened = open(&home);
    let state = reopened.load().unwrap().clone();
    assert_eq!((state.revision, state.counters.session), (2, 2));
    let skipped: Vec<(i64, usize)> = reopened
        .journal_skips()
        .iter()
        .map(|skip| (skip.sequence, skip.change_index))
        .collect();
    assert_eq!(skipped, [(2, 0), (2, 1)]);

    let snapshot = reopened.namespace_dir().join(COMPANY_STATE_FILE);
    let before = std::fs::read(&snapshot).unwrap();
    reopened.commit(&counters_event(3, 2, 3)).unwrap();
    assert_eq!(
        std::fs::read(&snapshot).unwrap(),
        before,
        "snapshot left to Node"
    );
    assert_eq!(open(&home).load().unwrap().revision, 3);
}

#[test]
fn a_journal_record_without_a_sequence_is_store_corrupt() {
    let home = TempHome::new("store");
    let mut first = open(&home);
    first.load().unwrap();
    first.commit(&counters_event(1, 0, 1)).unwrap();
    let mut bytes = std::fs::read(journal(&first)).unwrap();
    bytes.extend_from_slice(b"{\"changes\":[]}\n");
    std::fs::write(journal(&first), &bytes).unwrap();
    assert_eq!(
        open(&home).load().unwrap_err().code,
        "company_store_corrupt"
    );
}

/// Node writes `JSON.stringify` numbers: an integral double is `4200`, never `4200.0`.
#[test]
fn integral_numbers_are_written_the_way_node_writes_them() {
    let home = TempHome::new("store");
    let mut store = open(&home);
    store.load().unwrap();
    let node_journal =
        std::fs::read_to_string(fixtures().join("node-namespace").join(COMPANY_JOURNAL_FILE))
            .unwrap();
    for line in node_journal.lines().filter(|l| !l.trim().is_empty()) {
        store.commit(&serde_json::from_str(line).unwrap()).unwrap();
    }
    let snapshot = std::fs::read_to_string(store.namespace_dir().join(COMPANY_STATE_FILE)).unwrap();
    assert!(snapshot.contains("\"durationMs\": 4200,"), "{snapshot}");
    assert!(snapshot.contains("\"costUsd\": 0.0425"), "{snapshot}");
    let written = std::fs::read_to_string(journal(&store)).unwrap();
    assert!(written.contains("\"durationMs\":4200,"), "{written}");
    for text in [&snapshot, &written] {
        assert!(!text.contains(".0,") && !text.contains(".0\n") && !text.contains(".0}"));
    }
}

#[test]
fn artifact_ids_come_from_the_id_source_and_must_be_uuids() {
    let home = TempHome::new("store");
    let mut store = open(&home);
    let id = store.write_artifact(b"x", "text/plain").unwrap();
    assert_eq!(id, "00000000-0000-4000-8000-000000000001");
    assert!(store.has_artifact(&id));
    let mut bad = CompanyStore::open(
        StdFs,
        FixedId("../../escape"),
        &home.0,
        &home.workspace(),
        None,
    )
    .unwrap();
    let err = bad.write_artifact(b"x", "text/plain").unwrap_err();
    assert_eq!(err.code, "invalid_artifact_id");
    assert!(!home.0.join(".pixel-agents").join("escape.bin").exists());
}

/// `pa-domain` does no OS IO: ids come from the caller's [`IdSource`].
#[test]
fn pa_domain_draws_no_randomness_from_the_os() {
    let manifest = include_str!("../../../Cargo.toml");
    assert!(!manifest.contains("getrandom"), "{manifest}");
}
