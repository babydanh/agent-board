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

#[tokio::test(flavor = "multi_thread")]
async fn older_conversations_of_a_conductors_project_are_found_too() {
    let (lab, mut ws) = talked("xin chào").await;
    let id = "33333333-3333-4333-8333-333333333333";
    let line = |folder: &str| {
        json!({ "type": "user", "cwd": lab.root.join(folder),
                "message": { "role": "user", "content": "đổi màu nút, password=hunter2" } })
    };
    for (n, folder) in ["project", "elsewhere"].iter().enumerate() {
        std::fs::create_dir_all(lab.root.join(folder)).unwrap();
        let file = lab
            .root
            .join(format!("home/.claude/projects/{n}/{}.jsonl", &id[n..]));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("{}\n", line(folder))).unwrap();
    }
    let found = request(
        &mut ws,
        "f",
        "history.search",
        json!({ "query": "màu nút" }),
    )
    .await;
    let items = found["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "only the conductor's project: {found}");
    assert_eq!(items[0]["kind"], "session");
    assert_eq!(items[0]["id"], "o1");
    let hit = items[0]["hitId"].clone();
    let read = request(&mut ws, "r", "history.read", json!({ "hitId": hit })).await;
    assert_eq!(read["data"]["items"][0]["kind"], "user", "{read}");
    assert!(!read.to_string().contains("hunter2"), "{read}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn older_conversations_under_a_listed_account_are_found_too() {
    let (lab, mut ws) = talked("xin chào").await;
    let id = "44444444-4444-4444-8444-444444444444";
    let file = lab.account().join(format!("projects/p/{id}.jsonl"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let line = json!({ "type": "user", "cwd": lab.root.join("project"),
                       "message": { "role": "user", "content": "đổi màu nút" } });
    std::fs::write(file, format!("{line}\n")).unwrap();

    let query = json!({ "query": "màu nút" });
    let found = request(&mut ws, "f", "history.search", query).await;
    let items = found["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{found}");
    assert_eq!(items[0]["hitId"], format!("s:{id}"));
    let hit = json!({ "hitId": items[0]["hitId"] });
    let read = request(&mut ws, "r", "history.read", hit).await;
    assert_eq!(read["data"]["items"][0]["text"], "đổi màu nút", "{read}");
    lab.end().await;
}
