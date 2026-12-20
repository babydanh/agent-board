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
