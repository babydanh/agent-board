//! A habit is kept in the project's folder only on the user's word, over a real socket.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};

async fn call(ws: &mut Ws, id: &str, name: &str, params: Value) -> Value {
    ask(ws, id, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == id).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_habit_is_written_as_the_user_left_it_and_only_then() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let none = call(
        &mut ws,
        "a",
        "habit.keep",
        json!({ "id": "o1", "text": "x" }),
    )
    .await;
    assert_eq!(none["type"], "refused", "{none}");
    let block = r#"ECHO ```habit {"name":"viet-test","when":"sửa lỗi","always":true,"text":"Test trước"} ```"#;
    ask(
        &mut ws,
        "s",
        &json!({ "type": "send", "id": "o1", "text": block }),
    )
    .await;
    until(&mut ws, |m| {
        let one = &m["orchestra"];
        one["habit"]["name"] == "viet-test" && one["state"] == "idle"
    })
    .await;
    let file = lab.root.join("project/.claude/rules/viet-test.md");
    assert!(!file.exists());
    let params = json!({ "id": "o1", "text": "Test đỏ trước" });
    let kept = call(&mut ws, "b", "habit.keep", params).await;
    assert_eq!(kept["type"], "ack", "{kept}");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("Test đỏ trước")
    );
    lab.end().await;
}
