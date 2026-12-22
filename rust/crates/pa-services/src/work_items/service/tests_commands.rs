//! Commands (ports of `server/__tests__/workItemService.test.ts`, "`WorkItemService`: commands" and the
//! dispose case of its status pass block).

use pa_domain::company::work_items::model::WORK_ITEM_GRACE_MS;
use pa_protocol::messages::HerdrAgentStatus;
use serde_json::json;

use super::fake::{Fixture, PANE_A};

fn herdr(text: &str) -> serde_json::Value {
    json!({"text": text, "assignee": {"kind": "herdr", "paneId": PANE_A}})
}

#[tokio::test]
async fn create_should_queue_a_second_item_behind_a_busy_agent_and_send_it_when_the_agent_frees_up()
{
    let f = Fixture::open().await;
    f.fake.add_pane(PANE_A, HerdrAgentStatus::Idle, None, None);
    let first = f.create(herdr("A")).await;
    f.fake.set_pane(PANE_A, HerdrAgentStatus::Working);
    let second = f.create(herdr("B")).await;
    assert_eq!(f.status(&second), "queued");
    assert_eq!(f.item(&second)["reason"], "Chờ agent rảnh để nhận việc.");

    f.fake.set_pane(PANE_A, HerdrAgentStatus::Idle);
    f.settle().await;
    assert_eq!(f.status(&first), "review");
    assert_eq!(f.status(&second), "running");
    let prompts: Vec<String> = f
        .fake
        .d()
        .prompts
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].starts_with('A') && prompts[1].starts_with('B'));
}

#[tokio::test]
async fn dispose_should_stop_the_scheduled_checks() {
    let f = Fixture::open().await;
    f.fake.add_pane(PANE_A, HerdrAgentStatus::Idle, None, None);
    let id = f.create(herdr("Dừng")).await;
    f.svc.dispose();
    f.elapse(i64::try_from(WORK_ITEM_GRACE_MS).unwrap_or(i64::MAX))
        .await;
    assert_eq!(f.status(&id), "running");
}

#[tokio::test]
async fn create_should_answer_a_resent_create_with_the_first_item_and_send_nothing_twice() {
    let f = Fixture::open().await;
    f.fake.add_pane(PANE_A, HerdrAgentStatus::Idle, None, None);
    let command = json!({"requestId": "r-once", "text": "Một lần", "assignee": {"kind": "herdr", "paneId": PANE_A}});
    let first = f.create(command.clone()).await;
    let again = f.create(command).await;
    assert_eq!(again, first);
    assert_eq!(f.items().len(), 1);
    assert_eq!(f.fake.d().prompts.len(), 1);
}

#[tokio::test]
async fn create_should_refuse_what_it_cannot_deliver_and_store_nothing() {
    let f = Fixture::open().await;
    f.fake.add_pane(PANE_A, HerdrAgentStatus::Idle, None, None);
    let unknown = json!({"text": "x", "assignee": {"kind": "herdr", "paneId": "wA:p9"}});
    assert_eq!(
        f.refusal("create", unknown).await.0.as_deref(),
        Some("assignee_unknown")
    );
    f.fake.d().herdr_available = false;
    assert_eq!(
        f.refusal("create", herdr("x")).await.0.as_deref(),
        Some("herdr_unavailable")
    );
    f.fake.d().herdr_available = true;
    assert_eq!(
        f.refusal("create", herdr("   ")).await.0.as_deref(),
        Some("empty_text")
    );
    assert_eq!(f.items().len(), 0);
    assert_eq!(f.fake.d().prompts.len(), 0);
}

#[tokio::test]
async fn note_should_keep_an_agent_note_in_the_history_and_refuse_an_empty_one() {
    let f = Fixture::open().await;
    f.fake.add_pane(PANE_A, HerdrAgentStatus::Idle, None, None);
    let id = f.create(herdr("Làm")).await;
    let before = f.status(&id);
    f.ok(
        "note",
        json!({"id": id, "text": "  xong API, đang viết test  "}),
    )
    .await;
    assert_eq!(f.status(&id), before);
    assert_eq!(
        f.history(&id).last().map(String::as_str),
        Some("Agent báo: xong API, đang viết test")
    );
    let (code, _) = f.refusal("note", json!({"id": id, "text": " "})).await;
    assert_eq!(code.as_deref(), Some("work_item_note"));
}
