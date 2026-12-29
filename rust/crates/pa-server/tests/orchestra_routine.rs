//! Repeated work over a real socket: tried by hand first, then left alone.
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
async fn a_routine_runs_by_hand_in_a_worker_of_its_own_and_may_then_run_alone() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let routine = json!({ "owner": "o1", "name": "Canh lỗi", "on": "hour",
        "script": "echo hong", "words": "LÂU Xem lỗi này" });
    let added = call(&mut ws, "a", "routine.add", routine).await;
    assert_eq!(added["type"], "ack", "{added}");
    let list = call(&mut ws, "b", "routine.list", json!({})).await;
    let id = list["data"]["routines"][0]["id"].clone();
    let early = call(
        &mut ws,
        "c",
        "routine.alone",
        json!({ "id": id, "on": true }),
    )
    .await;
    assert_eq!(early["type"], "refused", "{early}");
    let run = call(&mut ws, "d", "routine.run", json!({ "id": id })).await;
    assert_eq!(run["type"], "ack", "{run}");
    let worker = until(&mut ws, |m| {
        m["orchestra"]["name"] == "Canh lỗi" && m["orchestra"]["state"] == "running"
    });
    let worker = worker.await["orchestra"].clone();
    assert_eq!(worker["role"], "worker");
    assert!(worker["chat"].to_string().contains("hong"), "{worker}");
    let mut seen = Value::Null;
    for _ in 0..100 {
        let list = call(&mut ws, "e", "routine.list", json!({})).await;
        seen = list["data"]["routines"][0].clone();
        if seen["last"].is_object() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(seen["last"]["ended"], "done", "{seen}");
    let alone = call(
        &mut ws,
        "f",
        "routine.alone",
        json!({ "id": id, "on": true }),
    )
    .await;
    assert_eq!(alone["type"], "ack", "{alone}");
    lab.end().await;
}
