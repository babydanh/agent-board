//! F9 over a real socket: the skills and prompts that "/" offers.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};

fn put(lab: &Lab, path: &str, text: &str) {
    let path = lab.root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

async fn lab() -> (Lab, Ws) {
    let lab = Lab::new().await;
    put(
        &lab,
        "home/.claude/skills/ship/SKILL.md",
        "---\nname: ship\ndescription: >\n  Đẩy lên\n  cho nhanh\n---\nbody",
    );
    put(
        &lab,
        "home/.claude/commands/vn/review.md",
        "---\ndescription: \"Soát code\"\n---\nbody",
    );
    put(
        &lab,
        "project/.claude/commands/fix.md",
        "Sửa lỗi $ARGUMENTS\nmore",
    );
    put(
        &lab,
        "project/.claude/skills/deploy/SKILL.md",
        "no front matter",
    );
    put(&lab, "project/.claude/commands/notes.txt", "not a prompt");
    let ws = lab.with_conductor().await;
    (lab, ws)
}

async fn request(ws: &mut Ws, id: &str, name: &str, params: Value) -> Value {
    ask(ws, id, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == id).await
}

fn names(reply: &Value) -> Vec<(String, String)> {
    let items = reply["data"]["items"].as_array().unwrap();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    items
        .iter()
        .map(|item| (text(&item["name"]), text(&item["source"])))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_project_and_the_user_offer_their_skills_and_prompts() {
    let (lab, mut ws) = lab().await;
    let all = request(&mut ws, "a", "library.list", json!({ "id": "o1" })).await;
    let pair = |name: &str, source: &str| (name.to_owned(), source.to_owned());
    assert_eq!(
        names(&all),
        [
            pair("deploy", "project"),
            pair("fix", "project"),
            pair("ship", "user"),
            pair("vn:review", "user"),
        ],
        "{all}"
    );
    let items = &all["data"]["items"];
    assert_eq!(items[1]["description"], "Sửa lỗi $ARGUMENTS");
    assert_eq!(items[2]["description"], "Đẩy lên cho nhanh");
    assert_eq!(items[2]["kind"], "skill");
    assert_eq!(items[3]["description"], "Soát code");

    let found = request(&mut ws, "q", "library.list", json!({ "query": "SOÁT" })).await;
    assert_eq!(names(&found), [pair("vn:review", "user")]);

    let item = items[1]["itemId"].clone();
    let read = request(&mut ws, "r", "library.read", json!({ "itemId": item })).await;
    assert_eq!(read["data"]["text"], "Sửa lỗi $ARGUMENTS\nmore", "{read}");
    assert_eq!(read["data"]["truncated"], false);
    let made_up = json!({ "itemId": "user:prompt:../../secret" });
    let refused = request(&mut ws, "s", "library.read", made_up).await;
    assert_eq!(refused["type"], "refused");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conductor_on_an_account_is_offered_what_that_account_has() {
    let (lab, mut ws) = lab().await;
    lab.account();
    put(&lab, "claude-work/commands/bill.md", "Lập hoá đơn");
    let choose = json!({ "id": "o1", "account": "Công ty" });
    let chosen = request(&mut ws, "c", "accounts.choose", choose).await;
    assert_ne!(chosen["type"], "refused", "{chosen}");

    let all = request(&mut ws, "a", "library.list", json!({ "id": "o1" })).await;
    let pair = |name: &str, source: &str| (name.to_owned(), source.to_owned());
    assert_eq!(
        names(&all),
        [
            pair("deploy", "project"),
            pair("fix", "project"),
            pair("bill", "user"),
        ],
        "{all}"
    );
    let item = json!({ "itemId": all["data"]["items"][2]["itemId"] });
    let read = request(&mut ws, "r", "library.read", item).await;
    assert_eq!(read["data"]["text"], "Lập hoá đơn", "{read}");

    let standard = request(&mut ws, "n", "library.list", json!({})).await;
    let ours = [pair("ship", "user"), pair("vn:review", "user")];
    assert_eq!(names(&standard), ours);
    lab.end().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_project_cannot_point_at_a_file_outside_it() {
    let (lab, mut ws) = lab().await;
    let link = lab.root.join("project/.claude/commands/leak.md");
    std::os::unix::fs::symlink(lab.root.join("secret.txt"), link).unwrap();
    let all = request(&mut ws, "a", "library.list", json!({ "id": "o1" })).await;
    assert!(!names(&all).iter().any(|(name, _)| name == "leak"), "{all}");
    lab.end().await;
}

/// A repository can hold links that lead in circles or out of it: they are not walked.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn linked_folders_of_a_project_are_not_walked() {
    let (lab, mut ws) = lab().await;
    let commands = lab.root.join("project/.claude/commands");
    std::os::unix::fs::symlink(".", commands.join("again")).unwrap();
    let reply = request(&mut ws, "a", "library.list", json!({ "id": "o1" })).await;
    let found = names(&reply);
    assert!(
        found.iter().all(|(name, _)| !name.starts_with("again")),
        "{found:?}"
    );
    lab.end().await;
}
