use serde_json::json;

use super::handler::{error_message, request_id};

const WHY: &str = "lý do";

fn failure(message: &serde_json::Value) -> serde_json::Value {
    error_message(message, "r1", WHY)
}

#[test]
fn error_message_should_answer_each_snapshot_section_in_its_own_type() {
    let snapshot =
        |section: &str| failure(&json!({"type": "librarySnapshotRequest", "section": section}));
    assert_eq!(
        snapshot("accounts"),
        json!({"type": "libraryAccountsSnapshot", "requestId": "r1", "accounts": [], "reason": WHY})
    );
    assert_eq!(
        snapshot("skills"),
        json!({"type": "librarySkillsSnapshot", "requestId": "r1", "skills": [], "reason": WHY})
    );
    assert_eq!(
        snapshot("mcp"),
        json!({"type": "libraryMcpSnapshot", "requestId": "r1", "servers": [], "reason": WHY})
    );
    assert_eq!(
        snapshot("claudeRoles"),
        json!({"type": "libraryClaudeRolesSnapshot", "requestId": "r1", "roles": [], "reason": WHY})
    );
    assert_eq!(
        snapshot("storage"),
        json!({"type": "libraryStorageSearchResult", "requestId": "r1", "kind": "workItems", "results": [], "reason": WHY})
    );
}

#[test]
fn error_message_should_echo_the_preview_id_and_source() {
    assert_eq!(
        failure(&json!({"type": "librarySkillPreviewRequest", "id": "abc", "sourceId": "s1"})),
        json!({"type": "librarySkillPreview", "requestId": "r1", "id": "abc", "sourceId": "s1", "content": "", "truncated": false, "reason": WHY})
    );
    assert_eq!(
        failure(&json!({"type": "librarySkillPreviewRequest", "id": 5})),
        json!({"type": "librarySkillPreview", "requestId": "r1", "id": "", "content": "", "truncated": false, "reason": WHY})
    );
}

#[test]
fn error_message_should_keep_a_known_storage_kind_and_fall_back_to_work_items() {
    assert_eq!(
        failure(&json!({"type": "libraryStorageSearchRequest", "kind": "proofs"}))["kind"],
        "proofs"
    );
    assert_eq!(
        failure(&json!({"type": "libraryStorageSearchRequest", "kind": "nope"}))["kind"],
        "workItems"
    );
}

#[test]
fn error_message_should_name_the_failed_command() {
    let command = |kind: &str| failure(&json!({"type": kind}));
    let expect = |name: &str| json!({"type": "libraryCommandResult", "requestId": "r1", "command": name, "ok": false, "reason": WHY});
    assert_eq!(command("libraryWorkItemRestore"), expect("restoreWorkItem"));
    assert_eq!(command("libraryAccountLogin"), expect("login"));
    assert_eq!(command("libraryClaudeRoleSet"), expect("setClaudeRole"));
    assert_eq!(command("librarySkillModeSet"), expect("setSkillMode"));
    assert_eq!(command("libraryMcpCheckRequest"), expect("checkMcp"));
}

#[test]
fn request_id_should_fall_back_to_the_all_zero_uuid_unless_the_message_has_a_string_one() {
    assert_eq!(request_id(&json!({"requestId": "abc"})), "abc");
    assert_eq!(
        request_id(&json!({"requestId": 5})),
        "00000000-0000-4000-8000-000000000000"
    );
    assert_eq!(
        request_id(&json!({})),
        "00000000-0000-4000-8000-000000000000"
    );
}
