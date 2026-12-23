//! F7 over a real socket: searching what the conductors said and did.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};

/// A conductor that was told something and answered.
async fn talked(text: &str) -> (Lab, Ws) {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let send = json!({ "type": "send", "id": "o1", "text": format!("ECHO {text}") });
    ask(&mut ws, "s", &send).await;
    until(&mut ws, |m| {
        m["type"] == "update"
            && m["orchestra"]["chat"]
                .as_array()
                .is_some_and(|chat| chat.iter().any(|item| item["kind"] == "text"))
    })
    .await;
    (lab, ws)
}

async fn request(ws: &mut Ws, id: &str, name: &str, params: Value) -> Value {
    ask(ws, id, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == id).await
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_said_is_found_and_its_conversation_can_be_read() {
    let (lab, mut ws) = talked("Sửa lưu Đội Hình, password=hunter2").await;
    let found = request(
        &mut ws,
        "f",
        "history.search",
        json!({ "query": "đội hình" }),
    )
    .await;
    assert_eq!(found["type"], "reply", "{found}");
    let items = found["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0]["kind"], "chat");
    assert_eq!(items[0]["title"], "Cáo");
    assert_eq!(items[0]["id"], "o1");
    assert!(items[0]["snippet"].as_str().unwrap().contains("Đội Hình"));
    assert!(!found.to_string().contains("hunter2"), "{found}");

    let hit = items[0]["hitId"].clone();
    let read = request(&mut ws, "r", "history.read", json!({ "hitId": hit })).await;
    let lines = read["data"]["items"].as_array().unwrap();
    assert_eq!(lines[0]["kind"], "user", "{read}");
    assert_eq!(lines[1]["kind"], "text");
    assert!(!read.to_string().contains("hunter2"), "{read}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_for_a_hidden_value_or_one_letter_finds_nothing() {
    let (lab, mut ws) = talked("password=hunter2").await;
    let found = request(
        &mut ws,
        "f",
        "history.search",
        json!({ "query": "hunter2" }),
    )
    .await;
    assert_eq!(found["data"], json!({ "items": [] }), "{found}");
    let short = request(&mut ws, "g", "history.search", json!({ "query": " p " })).await;
    assert_eq!(short["type"], "refused");
    let gone = request(&mut ws, "h", "history.read", json!({ "hitId": "c:o9" })).await;
    assert_eq!(gone["type"], "refused");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kind_narrows_the_search() {
    let (lab, mut ws) = talked("đội hình").await;
    let params = json!({ "query": "đội hình", "kind": "job" });
    let found = request(&mut ws, "f", "history.search", params).await;
    assert_eq!(found["data"], json!({ "items": [] }), "{found}");
    lab.end().await;
}
