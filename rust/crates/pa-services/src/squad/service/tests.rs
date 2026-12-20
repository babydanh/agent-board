//! The squad service against in-memory ports: Node's `squadService.test.ts` behaviors that the
//! conformance suite cannot reach from the board (rollbacks, dispose in flight, the turn cap).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use pa_protocol::messages::{SquadRunStatus, WorkItemStatus};
use serde_json::{Value, json};

use super::super::lock;
use super::SquadService;
use super::fake::{Fake, T0, session};
use crate::squad::ports::{LeaderFailure, PortError};

fn service(fake: &Arc<Fake>) -> Arc<SquadService> {
    SquadService::new("/work/folder".to_owned(), Arc::clone(fake) as _)
}

async fn call(
    service: &Arc<SquadService>,
    member: &str,
    command: Value,
) -> Result<Value, pa_rpc::RpcError> {
    service.call_then(member, command, |result| result).await
}

/// Waits until `check` holds (the service's tasks run on the runtime).
async fn until(mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("condition never held");
}

fn proposal_reply() -> String {
    json!({
        "assignments": [{ "assignee": "session:s1", "text": "Sửa nút lưu", "acceptance": "Nút lưu chạy" }],
        "note": "Giao một việc.",
        "done": false,
    })
    .to_string()
}

fn run_status(fake: &Fake) -> Option<SquadRunStatus> {
    fake.last_file()
        .and_then(|file| file.runs.first().map(|run| run.status))
}

fn code_of(error: &pa_rpc::RpcError) -> Option<String> {
    match error {
        pa_rpc::RpcError::Service { code, .. } => code.clone(),
        _ => None,
    }
}

#[tokio::test]
async fn request_should_propose_what_the_leader_answers_and_clear_the_live_line() {
    let fake = Fake::new();
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    fake.reply(Ok(proposal_reply()));
    let run = call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Sửa nút lưu" }),
    )
    .await
    .unwrap_or_else(|error| panic!("request: {error}"));
    until(|| run_status(&fake) == Some(SquadRunStatus::Proposed)).await;
    service.quiet().await;
    let file = fake.last_file().unwrap_or_else(|| panic!("saved"));
    assert_eq!(json!(file.runs[0].id), run);
    assert_eq!(file.runs[0].proposals[0].rows[0].text, "Sửa nút lưu");
    assert_eq!(file.runs[0].turns, 1);
    let lives = lock(&fake.lives).clone();
    assert_eq!(lives.len(), 2, "one start and one clear: {lives:?}");
    assert_eq!(lives[0]["live"]["phase"], "thinking");
    assert!(lives[1].get("live").is_none());
    let turns = lock(&fake.turns).clone();
    assert!(turns[0].prompt.contains("Sửa nút lưu"));
    assert_eq!(turns[0].started_at, lives[0]["live"]["startedAt"]);
}

#[tokio::test]
async fn a_resent_approve_should_create_the_items_once() {
    let fake = Fake::new();
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    fake.reply(Ok(proposal_reply()));
    let run = call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Việc" }),
    )
    .await
    .unwrap_or_default();
    until(|| run_status(&fake) == Some(SquadRunStatus::Proposed)).await;
    let file = fake.last_file().unwrap_or_else(|| panic!("saved"));
    let proposal = file.runs[0].proposals[0].clone();
    let approve = json!({ "requestId": "a1", "runId": run, "proposalId": proposal.id, "rows": proposal.rows });
    let (first, second) = tokio::join!(
        call(&service, "approve", approve.clone()),
        call(&service, "approve", approve)
    );
    assert!(first.is_ok() && second.is_ok());
    service.quiet().await;
    let created = lock(&fake.created).clone();
    assert_eq!(created.len(), 1, "one create for a double click");
    assert_eq!(created[0].1, proposal.id);
    assert_eq!(run_status(&fake), Some(SquadRunStatus::Working));
}

#[tokio::test]
async fn a_compact_run_should_approve_its_plan_and_end_done() {
    let fake = Fake::new();
    lock(&fake.view).message.settings.compact_squad = true;
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    let reply = json!({
        "assignments": [{ "assignee": "new-session", "text": "Làm A", "acceptance": "A xong" }],
        "note": "Đã chia.",
        "done": false,
    });
    fake.reply(Ok(reply.to_string()));
    call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Làm A" }),
    )
    .await
    .unwrap_or_default();
    until(|| run_status(&fake) == Some(SquadRunStatus::Done)).await;
    service.quiet().await;
    let file = fake.last_file().unwrap_or_else(|| panic!("saved"));
    let proposal = &file.runs[0].proposals[0].id;
    assert!(
        lock(&fake.compact).contains(proposal),
        "the work items read the compact proposal"
    );
    assert_eq!(lock(&fake.created)[0].1, *proposal);
}

#[tokio::test]
async fn an_automatic_approval_the_closing_work_items_refused_should_record_nothing() {
    let fake = Fake::new();
    lock(&fake.view).message.settings.compact_squad = true;
    *lock(&fake.create_error) = Some(PortError {
        code: Some("work_items_disposed".to_owned()),
        message: "Việc của thư mục này đã đóng.".to_owned(),
    });
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    let reply = json!({
        "assignments": [{ "assignee": "new-session", "text": "Làm A", "acceptance": "A xong" }],
        "note": "Đã chia.",
        "done": false,
    });
    fake.reply(Ok(reply.to_string()));
    call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Làm A" }),
    )
    .await
    .unwrap_or_default();
    until(|| !lock(&fake.created).is_empty()).await;
    // Not `quiet()`: a wrong retry would park a leader turn that never answers.
    tokio::time::sleep(Duration::from_millis(200)).await;
    // The folder is closing: no failure is written and no extra leader turn starts.
    let file = fake.last_file().unwrap_or_else(|| panic!("saved"));
    assert_eq!(file.runs[0].status, SquadRunStatus::Proposed);
    assert!(file.runs[0].error.is_none(), "{:?}", file.runs[0].error);
    assert_eq!(lock(&fake.turns).len(), 1);
    service.dispose();
    service.idle().await;
}

#[tokio::test]
async fn dispose_should_abort_the_turn_in_flight_and_save_nothing_after() {
    let fake = Fake::new();
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Việc" }),
    )
    .await
    .unwrap_or_default();
    until(|| !lock(&fake.turns).is_empty()).await;
    let saves = lock(&fake.saves).len();
    service.dispose();
    assert!(service.idle().await, "the last save reached the disk");
    assert_eq!(
        lock(&fake.saves).len(),
        saves,
        "the aborted turn saved nothing"
    );
    assert_eq!(run_status(&fake), Some(SquadRunStatus::Planning));
    // A late answer changes nothing.
    fake.reply(Ok(proposal_reply()));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(lock(&fake.saves).len(), saves);
}

#[tokio::test]
async fn a_failed_save_should_refuse_the_request_and_roll_it_back() {
    let fake = Fake::new();
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    fake.fail_saves.store(true, Ordering::SeqCst);
    let error = call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Việc" }),
    )
    .await
    .err()
    .unwrap_or_else(|| panic!("refused"));
    assert_eq!(code_of(&error).as_deref(), Some("company_command_failed"));
    assert_eq!(fake.last_state()["runs"], json!([]));
    fake.fail_saves.store(false, Ordering::SeqCst);
    // The rollback's own failed save does not refuse the next command.
    fake.reply(Ok(proposal_reply()));
    assert!(
        call(
            &service,
            "request",
            json!({ "requestId": "r2", "text": "Việc" })
        )
        .await
        .is_ok()
    );
    service.dispose();
    service.idle().await;
}

#[tokio::test]
async fn a_leader_error_should_fail_the_run_and_retry_should_ask_again() {
    let fake = Fake::new();
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    fake.reply(Err(LeaderFailure::Other("spawn omp ENOENT".to_owned())));
    let run = call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Việc" }),
    )
    .await
    .unwrap_or_default();
    until(|| run_status(&fake) == Some(SquadRunStatus::Failed)).await;
    let file = fake.last_file().unwrap_or_else(|| panic!("saved"));
    assert_eq!(
        file.runs[0].error.as_deref(),
        Some("Đội trưởng gặp lỗi: spawn omp ENOENT. Thử lại.")
    );
    fake.reply(Ok(proposal_reply()));
    call(
        &service,
        "retry",
        json!({ "requestId": "r2", "runId": run }),
    )
    .await
    .unwrap_or_default();
    until(|| run_status(&fake) == Some(SquadRunStatus::Proposed)).await;
    service.dispose();
    service.idle().await;
}

#[tokio::test]
async fn a_done_item_should_bring_its_result_to_the_next_turn() {
    let fake = Fake::new();
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    fake.reply(Ok(proposal_reply()));
    let run = call(
        &service,
        "request",
        json!({ "requestId": "r1", "text": "Việc" }),
    )
    .await
    .unwrap_or_default();
    until(|| run_status(&fake) == Some(SquadRunStatus::Proposed)).await;
    let proposal = fake.last_file().unwrap_or_else(|| panic!("saved")).runs[0].proposals[0].clone();
    let approve = json!({ "requestId": "a1", "runId": run, "proposalId": proposal.id, "rows": proposal.rows });
    call(&service, "approve", approve).await.unwrap_or_default();
    let item: pa_protocol::messages::WorkItem = serde_json::from_value(json!({
        "id": "11111111-1111-4111-8111-111111111111",
        "text": "Sửa nút lưu",
        "assignee": session("s1"),
        "status": "done",
        "sequence": 1,
        "priority": 2,
        "dependsOn": [],
        "history": [],
        "squadRunId": proposal.id,
        "result": "Đã sửa.",
        "createdAt": "2026-05-01T08:00:00.000Z",
        "updatedAt": "2026-05-01T08:05:00.000Z",
    }))
    .unwrap_or_else(|error| panic!("item: {error}"));
    lock(&fake.view).message.items.push(item.clone());
    fake.reply(Ok(
        json!({ "assignments": [], "note": "Xong.", "done": true }).to_string(),
    ));
    service.on_item_settled(&item);
    service.on_item_settled(&item);
    until(|| run_status(&fake) == Some(SquadRunStatus::Done)).await;
    service.quiet().await;
    let turns = lock(&fake.turns).clone();
    assert_eq!(turns.len(), 2, "one settle heard twice starts one turn");
    assert!(turns[1].prompt.contains("result: Đã sửa."));
    assert_eq!(item.status, WorkItemStatus::Done);
}

#[tokio::test]
async fn load_should_mark_a_turn_the_board_stopped_in_as_interrupted() {
    let fake = Fake::new();
    *lock(&fake.file) = Some(json!({
        "version": 1,
        "revision": 4,
        "runs": [{
            "id": "22222222-2222-4222-8222-222222222222",
            "request": "Việc cũ",
            "status": "planning",
            "turns": 0,
            "proposals": [],
            "pendingReviews": [],
            "history": [],
            "createdAt": "2026-05-01T07:00:00.000Z",
            "updatedAt": "2026-05-01T07:00:00.000Z",
        }],
    }));
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    service.quiet().await;
    let file = fake.last_file().unwrap_or_else(|| panic!("saved"));
    assert_eq!(file.revision, 5);
    assert_eq!(file.runs[0].status, SquadRunStatus::Failed);
    assert_eq!(
        file.runs[0].error.as_deref(),
        Some("Đội trưởng bị gián đoạn khi board tắt. Thử lại để hỏi lại.")
    );
    assert!(fake.clock.load(Ordering::SeqCst) > T0);
}

#[tokio::test]
async fn load_should_tell_the_work_items_the_compact_proposals_of_its_file() {
    let fake = Fake::new();
    *lock(&fake.file) = Some(json!({
        "version": 1,
        "revision": 2,
        "runs": [{
            "id": "33333333-3333-4333-8333-333333333333",
            "request": "Việc gọn",
            "status": "done",
            "turns": 1,
            "proposals": [{
                "id": "44444444-4444-4444-8444-444444444444",
                "turn": 1,
                "note": "",
                "rows": [{ "text": "Làm", "assignee": { "kind": "new-session" }, "dependsOn": [] }],
                "warnings": [],
                "status": "approved",
                "createdAt": "2026-05-01T07:00:00.000Z",
            }],
            "pendingReviews": [],
            "history": [],
            "createdAt": "2026-05-01T07:00:00.000Z",
            "updatedAt": "2026-05-01T07:00:00.000Z",
            "compact": true,
        }],
    }));
    let service = service(&fake);
    service.load().await.unwrap_or_else(|_| panic!("load"));
    // Nothing was interrupted, so nothing is saved; the work items still read the set at once.
    assert!(fake.last_file().is_none());
    assert_eq!(
        lock(&fake.compact).iter().cloned().collect::<Vec<_>>(),
        vec!["44444444-4444-4444-8444-444444444444".to_owned()]
    );
}
