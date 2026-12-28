//! What was run, over a real socket.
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
async fn a_shortened_output_is_brought_whole() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    // The worst a message has to hold: as long as is kept, every byte of it escaped.
    let printed = "\"\\".repeat(40_000);
    let said = |kind: &str, block: Value| json!({ "type": kind, "parent_tool_use_id": null, "message": { "content": [block] } });
    let lines = [
        said(
            "assistant",
            json!({ "type": "tool_use", "id": "t1", "name": "Bash",
            "input": { "command": "cat big" } }),
        ),
        said(
            "user",
            json!({ "type": "tool_result", "tool_use_id": "t1", "content": printed }),
        ),
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" }),
    ];
    let file = lab.root.join("replay.jsonl");
    std::fs::write(&file, lines.map(|line| line.to_string()).join("\n")).unwrap();
    let text = format!("REPLAY {}", file.display());
    ask(
        &mut ws,
        "s",
        &json!({ "type": "send", "id": "o1", "text": text }),
    )
    .await;
    let idle = until(&mut ws, |m| {
        let one = &m["orchestra"];
        one["state"] == "idle" && one["steps"][1].is_object()
    })
    .await;
    let list = call(&mut ws, "l", "trace.list", json!({ "id": "o1" })).await;
    let line = &list["data"]["items"][0];
    assert_eq!(
        (&line["what"], &line["exit"]),
        (&json!("cat big"), &json!(0)),
        "{list}"
    );
    assert_eq!(line["id"], idle["orchestra"]["steps"][1]["trace"]);
    let read = call(&mut ws, "r", "trace.read", json!({ "id": line["id"] })).await;
    let output = read["data"]["output"].as_str().expect("an output");
    assert!(output.len() > 60_000 && read["data"]["cut"].as_u64().unwrap() > 0);
    let other = call(&mut ws, "x", "trace.other", json!({})).await;
    assert_eq!(other["type"], "refused");
    lab.end().await;
}
