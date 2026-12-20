//! The status pass: dispatch, review, blocked and gone agents, queueing (Node's `workItemService.test.ts`).

use pa_protocol::messages::HerdrAgentStatus;
use serde_json::json;

use super::fake::{Fixture, PANE_A};

#[tokio::test]
async fn create_should_send_a_fresh_item_to_a_free_pane_and_review_it_with_the_screen_as_result() {
    let f = Fixture::open().await;
    f.fake.add_pane(PANE_A, HerdrAgentStatus::Idle, None, None);
    let id = f
        .create(
            json!({"text": "Sửa lỗi đăng nhập", "assignee": {"kind": "herdr", "paneId": PANE_A}}),
        )
        .await;
    let prompts = f.fake.d().prompts.clone();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].0, PANE_A);
    assert!(prompts[0].1.starts_with("Sửa lỗi đăng nhập"));
    assert_eq!(f.status(&id), "running");

    f.fake.set_pane(PANE_A, HerdrAgentStatus::Working);
    f.settle().await;
    assert_eq!(f.status(&id), "running");

    f.fake.set_pane(PANE_A, HerdrAgentStatus::Idle);
    f.fake.d().screen = "\nBước 1\n\nXong\n".to_owned();
    f.settle().await;
    assert_eq!(f.status(&id), "review");
    assert_eq!(f.item(&id)["result"], "Bước 1\nXong");
}

#[tokio::test]
async fn a_prompt_node_got_before_the_dispose_cut_its_answer_should_leave_the_item_running() {
    let f = Fixture::open().await;
    f.fake.add_session("s-worker", "idle", "worker", None);
    f.fake.d().unknown.insert("submit");
    let id = f
        .create(json!({"text": "Gửi lúc đóng", "assignee": {"kind": "session", "sessionId": "s-worker"}}))
        .await;
    f.settle().await;
    assert_eq!(f.fake.d().submits.len(), 1);
    // The agent may have the prompt: the next start's grace check decides, not a failure now.
    assert_eq!(f.status(&id), "running");
}

#[tokio::test]
async fn a_chat_node_opened_before_the_dispose_cut_its_answer_should_not_fail_the_item() {
    let f = Fixture::open().await;
    f.fake.d().unknown.insert("openChat");
    let id = f
        .create(json!({"text": "Mở phiên lúc đóng", "assignee": {"kind": "new-session"}}))
        .await;
    f.settle().await;
    // Still queued, a later pass may try again (after a real dispose none runs).
    assert!(f.fake.d().chats_opened >= 1);
    assert_eq!(f.status(&id), "queued");
}
