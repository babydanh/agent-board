//! F3 and F4 over a real socket: which programs can conduct, and with which account.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};

async fn call(ws: &mut Ws, name: &str, params: Value) -> Value {
    ask(ws, name, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == name).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engines_of_this_computer_are_listed() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let engines = call(&mut ws, "engines.list", json!({})).await["data"]["engines"].clone();
    assert_eq!(
        engines[0],
        json!({ "id": "claude", "name": "Claude Code", "installed": true, "version": "2.1.999" })
    );
    assert_eq!(engines[1]["id"], "omp");
    assert_eq!(engines[1]["installed"], true);
    assert!(
        engines[1]["note"]
            .as_str()
            .unwrap()
            .contains("chung thư mục")
    );
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_listed_by_name_and_chosen_for_a_conductor() {
    let lab = Lab::new().await;
    let dir = lab.root.join("claude-work");
    std::fs::create_dir(&dir).unwrap();
    std::fs::create_dir_all(lab.root.join("home").join(".pixel-agents")).unwrap();
    let list = json!([{ "name": "Công ty", "dir": dir }]);
    let file = lab.root.join("home/.pixel-agents/orchestra-accounts.json");
    std::fs::write(file, list.to_string()).unwrap();
    let mut ws = lab.with_conductor().await;

    let listed = call(&mut ws, "accounts.list", json!({ "engine": "claude" })).await;
    let names: Vec<&Value> = listed["data"]["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| &a["name"])
        .collect();
    assert_eq!(names, [&json!("Đang đăng nhập"), &json!("Công ty")]);
    // Names and states only: not even the folder.
    assert!(!listed.to_string().contains("claude-work"), "{listed}");

    let refused = call(
        &mut ws,
        "accounts.choose",
        json!({ "id": "o1", "account": "lạ" }),
    )
    .await;
    assert_eq!(refused["type"], "refused");
    ask(
        &mut ws,
        "c",
        &json!({ "type": "accounts.choose", "params": { "id": "o1", "account": "Công ty" } }),
    )
    .await;
    let chosen = |m: &Value| m["orchestra"]["account"]["name"] == "Công ty";
    until(&mut ws, chosen).await;
    lab.end().await;
}
