//! F5 over a real socket: a shell in the conductor's folder, followed, typed into and ended.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, next, until};

async fn lab() -> (Lab, Ws, String) {
    let lab = Lab::new().await;
    let first = lab.with_conductor().await;
    let mut ws = lab.connect().await;
    let snapshot = next(&mut ws).await;
    let id = snapshot["orchestras"][0]["id"].as_str().unwrap().to_owned();
    drop(first);
    (lab, ws, id)
}

/// The answer to a request: a reply's data, null for a bare yes, or the refusal's words.
async fn request(ws: &mut Ws, kind: &str, params: Value) -> Result<Value, String> {
    ask(ws, kind, &json!({ "type": kind, "params": params })).await;
    let answer = until(ws, |m| m["commandId"] == kind).await;
    match answer["type"].as_str().unwrap() {
        "refused" => Err(answer["message"].as_str().unwrap().to_owned()),
        _ => Ok(answer["data"].clone()),
    }
}

async fn start(ws: &mut Ws, id: &str) -> String {
    let params = json!({ "id": id, "cols": 100, "rows": 30 });
    let terminal = request(ws, "terminal.start", params).await.unwrap();
    assert_ne!(terminal["title"], "");
    terminal["terminalId"].as_str().unwrap().to_owned()
}

async fn follow(ws: &mut Ws, terminal: &str) {
    let open = json!({ "type": "open", "topic": "terminal", "params": { "terminalId": terminal } });
    ask(ws, "open", &open).await;
}

async fn push(ws: &mut Ws) -> Value {
    until(ws, |m| m["type"] == "push").await["data"].clone()
}

/// Reads pushes until the text they brought holds `wanted`.
async fn read_until(ws: &mut Ws, wanted: &str) {
    let mut text = String::new();
    while !text.contains(wanted) {
        text += push(ws).await["data"].as_str().unwrap_or_default();
    }
}

async fn type_line(ws: &mut Ws, terminal: &str, line: &str) {
    let params = json!({ "terminalId": terminal, "data": format!("{line}\r") });
    let typed = request(ws, "terminal.input", params).await;
    assert_eq!(typed, Ok(Value::Null));
}

async fn list(ws: &mut Ws, id: &str) -> Vec<Value> {
    let listed = request(ws, "terminal.list", json!({ "id": id })).await;
    listed.unwrap()["terminals"].as_array().unwrap().clone()
}

async fn until_none(ws: &mut Ws, id: &str) {
    for _ in 0..100 {
        if list(ws, id).await.is_empty() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the terminal is still there");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_runs_in_the_folder_and_shows_what_is_typed() {
    let (lab, mut ws, id) = lab().await;
    assert_eq!(list(&mut ws, &id).await, Vec::<Value>::new());
    let terminal = start(&mut ws, &id).await;
    follow(&mut ws, &terminal).await;
    let first = push(&mut ws).await;
    assert_eq!(first["kind"], "screen");
    assert_eq!((&first["cols"], &first["rows"]), (&json!(100), &json!(30)));
    // Its folder is the conductor's: what it writes there is found there.
    type_line(&mut ws, &terminal, "echo made > made.txt").await;
    type_line(&mut ws, &terminal, "echo one-two").await;
    read_until(&mut ws, "one-two").await;
    let made = lab.root.join("project").join("made.txt");
    for _ in 0..100 {
        if made.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(made.exists());
    let size = json!({ "terminalId": terminal, "cols": 90, "rows": 20 });
    let resized = request(&mut ws, "terminal.resize", size).await;
    assert_eq!(resized, Ok(Value::Null));
    // Ends the shell too: its folder could not be removed on Windows while it runs.
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_stays_while_nobody_looks_and_shows_its_screen_again() {
    let (lab, mut ws, id) = lab().await;
    let terminal = start(&mut ws, &id).await;
    follow(&mut ws, &terminal).await;
    type_line(&mut ws, &terminal, "echo still-here").await;
    read_until(&mut ws, "still-here").await;
    drop(ws);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let mut ws = lab.connect().await;
    next(&mut ws).await;
    let listed = list(&mut ws, &id).await;
    assert_eq!(listed[0]["terminalId"], json!(terminal));
    follow(&mut ws, &terminal).await;
    let screen = push(&mut ws).await;
    assert_eq!(screen["kind"], "screen");
    assert!(screen["data"].as_str().unwrap().contains("still-here"));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_that_exits_says_so_and_is_gone() {
    let (lab, mut ws, id) = lab().await;
    let terminal = start(&mut ws, &id).await;
    follow(&mut ws, &terminal).await;
    type_line(&mut ws, &terminal, "exit 3").await;
    let ended = until(&mut ws, |m| m["data"]["kind"] == "ended").await;
    assert_eq!(ended["data"]["code"], 3);
    until(&mut ws, |m| m["type"] == "closed" && m["open"] == "open").await;
    assert_eq!(list(&mut ws, &id).await, Vec::<Value>::new());
    follow(&mut ws, &terminal).await;
    let closed = until(&mut ws, |m| m["type"] == "closed").await;
    assert_eq!(closed["message"], "Terminal này đã đóng");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_ends_when_it_is_closed_or_its_conductor_is_removed() {
    let (lab, mut ws, id) = lab().await;
    let terminal = start(&mut ws, &id).await;
    let named = json!({ "terminalId": terminal });
    let ended = request(&mut ws, "terminal.end", named).await;
    assert_eq!(ended, Ok(Value::Null));
    until_none(&mut ws, &id).await;

    start(&mut ws, &id).await;
    ask(&mut ws, "remove", &json!({ "type": "remove", "id": id })).await;
    until_none(&mut ws, &id).await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_needs_a_conductor() {
    let (lab, mut ws, _) = lab().await;
    let params = json!({ "id": "nobody", "cols": 80, "rows": 24 });
    let refused = request(&mut ws, "terminal.start", params).await;
    assert_eq!(refused, Err("Không thấy nhạc trưởng này".to_owned()));
    lab.end().await;
}
