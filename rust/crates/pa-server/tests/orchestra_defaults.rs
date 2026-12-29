//! What a new session starts from, over a real socket.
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
async fn the_defaults_are_read_written_and_checked() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let first = call(&mut ws, "a", "defaults.read", json!({})).await;
    let start = json!({ "askPlan": true, "fullRights": true, "keepAwake": true });
    assert_eq!(first["data"], start);
    let chosen = json!({ "engine": "claude", "model": "sonnet", "askPlan": false, "fullRights": false, "keepAwake": true });
    let written = call(&mut ws, "b", "defaults.write", chosen.clone()).await;
    assert_eq!(written["type"], "ack", "{written}");
    let bad = json!({ "model": "--help", "askPlan": true, "keepAwake": true });
    let refused = call(&mut ws, "c", "defaults.write", bad).await;
    assert_eq!(refused["type"], "refused", "{refused}");
    let read = call(&mut ws, "d", "defaults.read", json!({})).await;
    assert_eq!(read["data"], chosen);
    lab.end().await;
}
