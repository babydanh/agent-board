//! Ports `server/__tests__/workItemCloud.test.ts`.

use std::collections::HashSet;

use pa_protocol::messages::{WorkItem, WorkItemCloudIssueState};
use serde_json::{Value, json};

use super::cloud::{
    OrchestratorComment, OrchestratorComments, count_uncommitted_files, missing_cloud_branch,
    parse_fast_handoff_result, parse_open_cloud_issues, parse_orchestrator_comment,
    parse_orchestrator_comments, update_cloud_handoff,
};
use super::model::parse_stored_item;
use super::worktree::CommandResult;

fn stored_item() -> Value {
    json!({
        "id": "00000000-0000-4000-8000-000000000042",
        "text": "Sửa API",
        "assignee": { "kind": "new-session" },
        "status": "done",
        "sequence": 1,
        "priority": 2,
        "dependsOn": [],
        "createdAt": "2026-05-01T08:00:00.000Z",
        "updatedAt": "2026-05-01T08:00:00.000Z",
        "history": [],
        "worktree": { "path": "D:\\work\\item", "branch": "squad-42" },
    })
}

fn with(mut value: Value, key: &str, field: Value) -> Value {
    value[key] = field;
    value
}

// workItemCloud.test.ts > parseStoredItem cloud field > persists a valid cloud handoff state
#[test]
fn stored_item_keeps_a_valid_cloud_record() {
    let cloud = json!({
        "issue": 42,
        "url": "https://github.com/babydanh/agent-orchestrator/issues/42",
        "branch": "squad-42",
        "repo": "D:\\work\\repo",
        "state": "finished",
        "startedAt": "2026-05-01T08:00:00.000Z",
        "summary": "Hoàn tất trên cloud",
        "logUrl": "https://github.com/babydanh/agent-orchestrator/actions/runs/123",
    });
    let parsed = parse_stored_item(&with(stored_item(), "cloud", cloud.clone())).unwrap();
    assert_eq!(serde_json::to_value(parsed.cloud).unwrap(), cloud);
}

// ... > drops an invalid optional cloud record without losing the work item
#[test]
fn stored_item_drops_an_invalid_cloud_record() {
    let parsed = parse_stored_item(&with(
        stored_item(),
        "cloud",
        json!({ "issue": "42", "state": "unknown" }),
    ))
    .unwrap();
    assert_eq!(parsed.id, "00000000-0000-4000-8000-000000000042");
    assert_eq!(parsed.cloud, None);
}

fn command(code: i32, stdout: &str) -> CommandResult {
    CommandResult {
        code,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

// workItemCloud.test.ts > parseFastHandoffResult > reads an Issue URL from either success line: %s
#[test]
fn fast_handoff_reads_the_issue_url_from_either_success_line() {
    for (stdout, issue) in [
        (
            ">>> KICH HOAT CLOUD THANH CONG! LINK ISSUE: https://github.com/babydanh/agent-orchestrator/issues/42",
            42,
        ),
        (
            ">>> DA KICH HOAT QUA GH CLI: https://github.com/babydanh/agent-orchestrator/issues/43",
            43,
        ),
    ] {
        let parsed = parse_fast_handoff_result(&command(0, stdout)).unwrap();
        assert!(parsed.url.contains("/issues/"));
        assert_eq!(parsed.issue, issue);
    }
}

// ... > rejects exit 2 with the script refusal line
#[test]
fn fast_handoff_rejects_exit_2_with_the_refusal_line() {
    let error = parse_fast_handoff_result(&command(2, ">>> DUNG HANDOFF: khong tao duoc Issue"))
        .unwrap_err();
    assert!(error.contains("DUNG HANDOFF"));
}

// Extra (no Node test): the fallbacks of a failed or silent run.
#[test]
fn fast_handoff_explains_a_failed_or_silent_run() {
    assert_eq!(
        parse_fast_handoff_result(&command(3, "")).unwrap_err(),
        "fast-handoff thoát với mã 3."
    );
    assert_eq!(
        parse_fast_handoff_result(&command(0, "ok")).unwrap_err(),
        "fast-handoff thành công nhưng không tìm thấy URL Issue."
    );
    let lower = parse_fast_handoff_result(&command(
        0,
        "link issue:\nHTTPS://github.com/babydanh/agent-orchestrator/issues/7x",
    ))
    .unwrap();
    assert_eq!(
        (lower.issue, lower.url.as_str()),
        (7, "HTTPS://github.com/babydanh/agent-orchestrator/issues/7")
    );
}

// workItemCloud.test.ts > parseOrchestratorComment > reads the status summary and log link from the marker comment
#[test]
fn orchestrator_comment_reads_summary_and_log() {
    let body = [
        "**OMP Orchestrator:**",
        "✅ Hoàn tất trên cloud",
        "- repo: nhánh omp/issue-42, 3 file khác main",
        "Log: https://github.com/babydanh/agent-orchestrator/actions/runs/123",
    ]
    .join("\n");
    assert_eq!(
        parse_orchestrator_comment(&body),
        Some(OrchestratorComment {
            summary: "✅ Hoàn tất trên cloud".to_owned(),
            log_url: Some(
                "https://github.com/babydanh/agent-orchestrator/actions/runs/123".to_owned()
            ),
        })
    );
}

fn item() -> WorkItem {
    let parsed = parse_stored_item(&json!({
        "id": "00000000-0000-4000-8000-000000000042",
        "text": "Sửa API",
        "assignee": { "kind": "new-session" },
        "status": "done",
        "sequence": 1,
        "priority": 2,
        "dependsOn": [],
        "createdAt": "2026-05-01T08:00:00.000Z",
        "updatedAt": "2026-05-01T08:00:00.000Z",
        "history": [{ "at": "2026-05-01T08:00:00.000Z", "kind": "note", "message": "Đã thử API" }],
        "worktree": { "path": "D:\\work\\item", "branch": "squad-42" },
        "acceptance": "Kiểm thử API đạt",
    }))
    .unwrap();
    super::model::to_work_item(&parsed)
}

// workItemCloud.test.ts > cloud helper formatting and parsing > writes the handoff template fields and appends updates without replacing prior notes
#[test]
fn handoff_writes_the_template_and_appends_updates() {
    let fresh = update_cloud_handoff(None, &item(), "2026-05-01T08:30:00.000Z");
    assert!(fresh.contains("# Handoff: Sửa API"));
    assert!(
        fresh.contains(
            "Cập nhật: 2026-05-01 08:30 · bởi: omp · nhánh: squad-42 · OpenSpec: không có"
        )
    );
    assert!(fresh.contains("Xong khi: Kiểm thử API đạt"));
    assert!(fresh.contains("| note | Đã thử API | 2026-05-01T08:00:00.000Z |"));
    assert!(fresh.contains("## Ràng buộc đang có\n- không đổi (đã so)"));
    let appended = update_cloud_handoff(Some("ghi chú cũ\n"), &item(), "2026-05-01T09:00:00.000Z");
    assert!(appended.contains("ghi chú cũ"));
    assert!(appended.contains("## Cập nhật 2026-05-01 09:00 từ Agent Board"));
}

// ... > counts the baseline as dirty before handoff but can ignore it during pull
#[test]
fn counts_the_baseline_unless_told_to_ignore_it() {
    let status = "?? .ripwire_quality_baseline\n M src/work.ts\n";
    assert_eq!(count_uncommitted_files(status, false), 2);
    assert_eq!(count_uncommitted_files(status, true), 1);
}

// ... > lists unlinked handoff Issues and parses paginated orchestrator comments
#[test]
fn lists_unlinked_issues_and_parses_paginated_comments() {
    let listed = json!([
        {
            "number": 42,
            "title": "[Handoff] Sửa API",
            "url": "https://github.com/babydanh/agent-orchestrator/issues/42",
            "createdAt": "2026-05-01T08:00:00Z",
            "body": "- **Repo mục tiêu**: D:\\work\\repo",
        },
        { "number": 43, "title": "[Bug] khác", "url": "url", "createdAt": "2026-05-01T08:00:00Z" },
    ])
    .to_string();
    assert_eq!(
        parse_open_cloud_issues(&listed, &HashSet::from([42])),
        Some(vec![])
    );
    let single = json!([{
        "number": 42,
        "title": "[Handoff] Sửa API",
        "url": "https://github.com/babydanh/agent-orchestrator/issues/42",
        "createdAt": "2026-05-01T08:00:00Z",
        "body": "- **Repo mục tiêu**: D:\\work\\repo",
    }])
    .to_string();
    let issues = parse_open_cloud_issues(&single, &HashSet::new()).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].repo.as_deref(), Some("D:\\work\\repo"));
    assert_eq!(issues[0].state, WorkItemCloudIssueState::Running);
    let comments = json!([[{ "body": "**OMP Orchestrator:**\nHoàn tất\nLog: https://github.com/actions/runs/1" }]]).to_string();
    assert_eq!(
        parse_orchestrator_comments(&comments),
        OrchestratorComments::Found(OrchestratorComment {
            summary: "Hoàn tất".to_owned(),
            log_url: Some("https://github.com/actions/runs/1".to_owned()),
        })
    );
}

// Extra (no Node test): malformed and markerless comment lists, a missing branch, and the repo line
// that the multiline regex reads across a blank remainder.
#[test]
fn tells_malformed_comments_from_none_and_reads_edge_lines() {
    assert_eq!(
        parse_orchestrator_comments("nope"),
        OrchestratorComments::Malformed
    );
    assert_eq!(
        parse_orchestrator_comments("{}"),
        OrchestratorComments::Malformed
    );
    assert_eq!(
        parse_orchestrator_comments("[{\"body\":\"hi\"}]"),
        OrchestratorComments::NoMarker
    );
    assert!(missing_cloud_branch(
        "fatal: couldn't find remote ref omp/issue-1"
    ));
    assert!(missing_cloud_branch("error: Couldn’t find remote branch x"));
    assert!(!missing_cloud_branch("fatal: something else"));
    let issue = |body: &str| {
        let output = json!([{ "number": 1, "title": "[Handoff] x", "url": "u", "createdAt": "c", "body": body }]).to_string();
        parse_open_cloud_issues(&output, &HashSet::new()).unwrap()[0]
            .repo
            .clone()
    };
    assert_eq!(
        issue("intro\n* Repo Mục Tiêu :  V:/repo  \nnext"),
        Some("V:/repo".to_owned())
    );
    assert_eq!(
        issue("- Repo mục tiêu:   \nnext line"),
        Some("next line".to_owned())
    );
    assert_eq!(issue("no repo here"), None);
}
