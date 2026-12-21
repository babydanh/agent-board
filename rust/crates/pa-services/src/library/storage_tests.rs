use std::collections::HashMap;

use serde_json::json;

use super::storage::{
    EventRow, ProofIndex, SessionRow, filter_archived, filter_sessions, list_proof_files,
    parse_iso_millis, parse_openviking_output, redact_secrets, resolve_proof_candidate,
};
use super::test_support::TempDir;

#[test]
fn redact_secrets_should_hide_bearer_tokens_named_values_and_known_token_shapes() {
    assert_eq!(
        redact_secrets(
            "Authorization: Bearer abc.def== and password=hunter2 sk-0123456789abcdef0123 end"
        ),
        "Authorization: [redacted] [redacted] and password=[redacted] [redacted] end"
    );
    assert_eq!(
        redact_secrets("API_KEY = \"abc123\", token: ghp_0123456789abcdefghij0123 secret"),
        "API_KEY = [redacted]\", token: [redacted] secret"
    );
}

#[test]
fn parse_openviking_output_should_read_the_rows_of_a_json_payload() {
    let output = r#"noise {"result":{"results":[{"uri":"viking://a","summary":"About a Bearer tok","score":0.5},{"id":"x"},5,{"uri":""}]}}"#;
    assert_eq!(
        parse_openviking_output(output),
        [
            json!({"id": "ov:0:viking://a", "kind": "openViking", "title": "viking://a", "uri": "viking://a", "description": "About a Bearer [redacted]", "score": 0.5}),
            json!({"id": "ov:1:x", "kind": "openViking", "title": "x", "uri": "x", "description": ""}),
        ]
    );
}

#[test]
fn parse_openviking_output_should_fall_back_to_the_first_ten_plain_lines() {
    let output = "first line\n\n  second password=abc  \n";
    assert_eq!(
        parse_openviking_output(output),
        [
            json!({"id": "ov:0:first line", "kind": "openViking", "title": "first line", "description": "first line"}),
            json!({"id": "ov:1:second password=[redacted]", "kind": "openViking", "title": "second password=[redacted]", "description": "second password=[redacted]"}),
        ]
    );
}

#[test]
fn parse_iso_millis_should_read_iso_forms_and_refuse_the_rest() {
    assert_eq!(
        parse_iso_millis("2026-01-01T00:00:00.000Z"),
        Some(1_767_225_600_000)
    );
    assert_eq!(parse_iso_millis("2026-01-01"), Some(1_767_225_600_000));
    assert_eq!(
        parse_iso_millis("2026-01-01T00:00:00+01:00"),
        Some(1_767_222_000_000)
    );
    assert_eq!(parse_iso_millis("2026-13-01"), None);
    assert_eq!(parse_iso_millis("garbage"), None);
    assert_eq!(parse_iso_millis(""), None);
}

const NOW: i64 = 1_800_000_000_000;

fn item(id: &str, status: &str, updated: &str, extra: &serde_json::Value) -> serde_json::Value {
    let mut value = json!({"id": id, "text": format!("task {id}"), "status": status, "updatedAt": updated,
        "reason": "why", "assignee": {"kind": "agent", "sessionId": "s1"}});
    if let (Some(base), Some(more)) = (value.as_object_mut(), extra.as_object()) {
        base.extend(more.clone());
    }
    value
}

#[test]
fn filter_archived_should_keep_finished_items_older_than_a_week_unless_restored_since() {
    let items = [
        item("a", "done", "2026-01-01T00:00:00Z", &json!({})),
        item("b", "done", "2027-01-14T00:00:00Z", &json!({})),
        item("c", "running", "2026-01-01T00:00:00Z", &json!({})),
        item(
            "d",
            "failed",
            "2026-01-01T00:00:00Z",
            &json!({"restoredAt": "2026-01-02T00:00:00Z"}),
        ),
        item(
            "e",
            "dismissed",
            "2026-01-01T00:00:00Z",
            &json!({"restoredAt": "2025-12-01T00:00:00Z", "repo": "Web"}),
        ),
        item("f", "done", "not a date", &json!({})),
    ];
    let ids = |query: &str, repo: &str| -> Vec<String> {
        filter_archived(&items, query, repo, NOW)
            .iter()
            .map(|v| v["id"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    assert_eq!(ids("", ""), ["a", "e"]);
    assert_eq!(ids("", "web"), ["e"]);
    assert_eq!(ids("task a", ""), ["a"]);
    assert_eq!(ids("s1", ""), ["a", "e"]);
}

fn session(id: &str, kind: Option<&str>, cwd: &str, started: Option<&str>) -> SessionRow {
    SessionRow {
        session_id: id.to_owned(),
        cwd: Some(cwd.to_owned()),
        agent_kind: kind.map(str::to_owned),
        agent_name: Some("Bob".to_owned()),
        started_at: started.map(str::to_owned),
        last_seen: Some("2026-03-01T00:00:00Z".to_owned()),
        ended_at: None,
        state: Some("idle".to_owned()),
    }
}

#[test]
fn filter_sessions_should_title_describe_and_count_edits() {
    let sessions = [session(
        "s1",
        Some("claude"),
        "/work/app",
        Some("2026-02-01T00:00:00Z"),
    )];
    let events = [
        EventRow {
            id: 1,
            session_id: "s1".to_owned(),
            kind: "edit".to_owned(),
            path: Some("a".to_owned()),
            path_key: Some("k1".to_owned()),
            repo: Some("web".to_owned()),
        },
        EventRow {
            id: 2,
            session_id: "s1".to_owned(),
            kind: "write".to_owned(),
            path: None,
            path_key: Some("k1".to_owned()),
            repo: None,
        },
        EventRow {
            id: 3,
            session_id: "s1".to_owned(),
            kind: "read".to_owned(),
            path: Some("z".to_owned()),
            path_key: None,
            repo: None,
        },
    ];
    let request = json!({});
    let results =
        filter_sessions(&sessions, &events, &request, &HashMap::default()).expect("filter");
    assert_eq!(
        results,
        [json!({
            "id": "session:s1", "kind": "sessions", "title": "claude · Bob",
            "description": "2026-02-01T00:00:00Z — 2026-03-01T00:00:00Z", "repo": "web", "cwd": "/work/app",
            "timestamp": "2026-02-01T00:00:00Z", "editedFileCount": 1, "status": "idle",
        })]
    );
}

#[test]
fn filter_sessions_should_apply_agent_type_date_and_text_filters() {
    let sessions = [
        session(
            "s1",
            Some("claude"),
            "/work/app",
            Some("2026-02-01T00:00:00Z"),
        ),
        session("s2", None, "/work/other", Some("2026-02-10T00:00:00Z")),
        session("s3", Some("agy"), "/work/app", None),
    ];
    let ids = |request: serde_json::Value| -> Vec<String> {
        filter_sessions(&sessions, &[], &request, &HashMap::default())
            .expect("filter")
            .iter()
            .map(|v| v["id"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    assert_eq!(ids(json!({"agentType": "main"})), ["session:s2"]);
    assert_eq!(
        ids(json!({"from": "2026-02-05"})),
        ["session:s2", "session:s3"]
    );
    assert_eq!(ids(json!({"to": "2026-02-05"})), ["session:s1"]);
    assert_eq!(ids(json!({"query": "OTHER"})), ["session:s2"]);
    assert_eq!(
        ids(json!({"repo": "/work/app"})),
        ["session:s1", "session:s3"]
    );
    assert_eq!(ids(json!({"from": "nope"})).len(), 0);
}

#[test]
fn proof_index_should_forget_the_oldest_id_past_its_cap() {
    let mut index = ProofIndex::with_cap(2);
    index.insert("a".to_owned(), "pa".to_owned());
    index.insert("b".to_owned(), "pb".to_owned());
    index.insert("c".to_owned(), "pc".to_owned());
    assert_eq!(
        (index.get("a"), index.get("b"), index.get("c")),
        (None, Some("pb"), Some("pc"))
    );
}

#[test]
fn list_proof_files_should_scan_report_folders_of_repos_and_worktrees_by_extension_and_depth() {
    let project = TempDir::new("proofs");
    project.write("HethongBackendApi_QuanlyGiaiDau/build/reports/a.png", "x");
    project.write(
        "HethongBackendApi_QuanlyGiaiDau/build/reports/notes.txt",
        "x",
    );
    project.write(
        "HethongBackendApi_QuanlyGiaiDau/build/reports/d1/d2/b.HTML",
        "x",
    );
    project.write(
        "HethongFrontEndWeb_QLgiaidau.worktrees/lane/build/reports/c.json",
        "x",
    );
    project.write(
        "HethongFrontEndApp_QLgiaidau/build/reports/1/2/3/4/5/6/7/deep.png",
        "x",
    );
    project.write(
        "HethongFrontEndApp_QLgiaidau/build/reports/1/2/3/4/5/6/ok.png",
        "x",
    );
    let found = list_proof_files(&project.text());
    let mut names: Vec<_> = found
        .iter()
        .map(|p| p.rsplit(['/', '\\']).next().unwrap_or_default().to_owned())
        .collect();
    // Entries come in read_dir order, which the file system decides (NTFS sorts, APFS does not).
    names.sort();
    assert_eq!(names, ["a.png", "b.HTML", "c.json", "ok.png"]);
}

#[test]
fn resolve_proof_candidate_should_accept_a_file_inside_a_root_only() {
    let root = TempDir::new("proof-root");
    let outside = TempDir::new("proof-outside");
    let inside = root.write("repo/build/reports/a.png", "x");
    let stray = outside.write("b.png", "x");
    let roots = [root.text()];
    let resolved = resolve_proof_candidate(&inside.to_string_lossy(), &roots).expect("inside");
    assert!(resolved.ends_with("a.png"));
    assert!(resolve_proof_candidate(&stray.to_string_lossy(), &roots).is_err());
    let dotted = format!("{}/repo/../repo/build/reports/a.png", root.text());
    assert!(resolve_proof_candidate(&dotted, &roots).is_err());
    assert!(
        resolve_proof_candidate(
            &format!("{}/repo/build/reports/missing.png", root.text()),
            &roots
        )
        .is_err()
    );
}
