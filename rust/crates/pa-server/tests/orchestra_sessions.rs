//! F6 over a real socket: sessions started outside the app.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};

const ONE: &str = "11111111-1111-4111-8111-111111111111";
const TWO: &str = "22222222-2222-4222-8222-222222222222";

/// A file written an hour ago.
fn put(path: &Path, lines: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: Vec<String> = lines.iter().map(ToString::to_string).collect();
    std::fs::write(path, text.join("\n") + "\n").unwrap();
    age(path, Duration::from_hours(1));
}

/// The record of a process that runs: written now, as one older than the process is not its own.
fn put_record(path: &Path, record: Value) {
    put(path, &[record]);
    age(path, Duration::ZERO);
}

fn age(path: &Path, by: Duration) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - by).unwrap();
}

fn claude_file(lab: &Lab, id: &str) -> PathBuf {
    lab.root.join(format!("home/.claude/projects/p/{id}.jsonl"))
}

/// A Claude Code session of a terminal in `folder`.
fn claude_session(lab: &Lab, id: &str, folder: &str) {
    session_at(&claude_file(lab, id), lab, folder);
}

fn session_at(file: &Path, lab: &Lab, folder: &str) {
    let folder = lab.root.join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let line = |kind: &str, content: Value| {
        json!({ "type": kind, "cwd": folder, "timestamp": "2026-12-22T10:00:00.000Z",
                "message": { "role": kind, "content": content } })
    };
    let meta = json!({ "type": "user", "isMeta": true, "cwd": folder,
                       "message": { "role": "user", "content": "not said" } });
    put(
        file,
        &[
            json!({ "type": "queue-operation", "content": "x" }),
            meta,
            line("user", json!("Sửa nút đăng nhập, token=abc123")),
            line(
                "assistant",
                json!([
                    { "type": "thinking", "thinking": "hm" },
                    { "type": "text", "text": "Đã sửa" },
                    { "type": "tool_use", "name": "Bash", "input": { "command": "cargo test" } },
                ]),
            ),
            line("user", json!([{ "type": "tool_result", "content": "ok" }])),
        ],
    );
}

async fn request(ws: &mut Ws, id: &str, name: &str, params: Value) -> Value {
    ask(ws, id, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == id).await
}

async fn list(ws: &mut Ws, id: &str) -> Vec<Value> {
    let reply = request(ws, id, "sessions.list", json!({})).await;
    reply["data"]["items"].as_array().expect("a list").clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_session_is_listed_read_and_taken_over() {
    let lab = Lab::new().await;
    claude_session(&lab, ONE, "other");
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;

    let items = list(&mut ws, "l").await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["sessionId"], ONE);
    assert_eq!(items[0]["engine"], "claude");
    assert_eq!(items[0]["source"], "terminal");
    assert_eq!(items[0]["live"], false);
    assert_eq!(items[0]["title"], "Sửa nút đăng nhập, token=[đã che]");

    let read = request(&mut ws, "r", "sessions.read", json!({ "sessionId": ONE })).await;
    let lines = read["data"]["items"].as_array().unwrap();
    let kinds: Vec<_> = lines.iter().map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["user", "text", "tool", "result"], "{read}");
    assert_eq!(lines[2]["text"], "Bash cargo test");
    assert!(!read.to_string().contains("abc123"), "{read}");

    let take = json!({ "sessionId": ONE, "name": "Sóc" });
    let taken = request(&mut ws, "t", "sessions.take", take.clone()).await;
    let id = taken["data"]["id"].as_str().expect("an id").to_owned();
    // The next message goes on with that session.
    let send = json!({ "type": "send", "id": id, "text": "ECHO tiếp" });
    ask(&mut ws, "s", &send).await;
    until(&mut ws, |m| {
        m["type"] == "update"
            && m["orchestra"]["state"] == "idle"
            && m["orchestra"]["chat"]
                .as_array()
                .is_some_and(|c| c.len() == 2)
    })
    .await;
    let argv = std::fs::read_to_string(lab.root.join("other").join("argv.log")).unwrap();
    assert!(argv.contains(&format!("\"--resume\",\"{ONE}\"")), "{argv}");

    let again = request(&mut ws, "u", "sessions.take", take).await;
    assert_eq!(again["type"], "refused", "{again}");
    lab.end().await;
}

/// The folder of an account keeps its own sessions: `--resume` finds one only there.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_of_an_account_goes_on_with_that_account() {
    let lab = Lab::new().await;
    let account = lab.account();
    session_at(
        &account.join(format!("projects/p/{ONE}.jsonl")),
        &lab,
        "other",
    );
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let items = list(&mut ws, "l").await;
    assert_eq!(items.len(), 1, "{items:?}");
    let read = request(&mut ws, "r", "sessions.read", json!({ "sessionId": ONE })).await;
    assert_eq!(read["data"]["items"][1]["text"], "Đã sửa", "{read}");

    let take = json!({ "sessionId": ONE, "name": "Sóc" });
    let taken = request(&mut ws, "t", "sessions.take", take).await;
    let id = taken["data"]["id"].as_str().expect("an id").to_owned();
    let send = json!({ "type": "send", "id": id, "text": "ECHO tiếp" });
    ask(&mut ws, "s", &send).await;
    let done = until(&mut ws, |m| {
        m["orchestra"]["state"] == "idle"
            && m["orchestra"]["chat"]
                .as_array()
                .is_some_and(|c| c.len() == 2)
    })
    .await;
    assert_eq!(done["orchestra"]["account"]["name"], "Công ty");
    let noted = |name: &str| std::fs::read_to_string(lab.root.join("other").join(name)).unwrap();
    assert!(noted("argv.log").contains(&format!("\"--resume\",\"{ONE}\"")));
    assert_eq!(noted("config.log").trim(), json!(account).to_string());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_runs_under_an_account_is_refused() {
    let lab = Lab::new().await;
    let account = lab.account();
    session_at(
        &account.join(format!("projects/p/{ONE}.jsonl")),
        &lab,
        "one",
    );
    let record = json!({ "pid": std::process::id(), "sessionId": ONE });
    put_record(&account.join("sessions/1.json"), record);
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let take = json!({ "sessionId": ONE, "name": "Sóc" });
    let refused = request(&mut ws, "t", "sessions.take", take).await;
    let message = refused["message"].as_str().unwrap_or_default();
    assert!(message.contains("đang chạy"), "{refused}");
    lab.end().await;
}

/// Cut first, half a key would no longer look like one.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_at_the_end_of_a_title_is_hidden_before_the_title_is_cut() {
    let lab = Lab::new().await;
    let folder = lab.root.join("other");
    std::fs::create_dir_all(&folder).unwrap();
    let asked = format!("{} ghp_{}", "x".repeat(60), "b2".repeat(15));
    put(
        &claude_file(&lab, ONE),
        &[json!({ "type": "user", "cwd": folder,
                  "message": { "role": "user", "content": asked } })],
    );
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let items = list(&mut ws, "l").await;
    assert_eq!(items[0]["title"], format!("{} [đã che]", "x".repeat(60)));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_opened_again_after_the_take_over_is_refused_at_the_first_message() {
    let lab = Lab::new().await;
    claude_session(&lab, ONE, "other");
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let take = json!({ "sessionId": ONE, "name": "Sóc" });
    let taken = request(&mut ws, "t", "sessions.take", take).await;
    let id = taken["data"]["id"].as_str().expect("an id").to_owned();
    let record = lab.root.join("home/.claude/sessions/1.json");
    put_record(
        &record,
        json!({ "pid": std::process::id(), "sessionId": ONE }),
    );

    let send = json!({ "type": "send", "id": id, "text": "ECHO tiếp" });
    ask(&mut ws, "s", &send).await;
    let refused = until(&mut ws, |m| m["commandId"] == "s").await;
    assert_eq!(refused["type"], "refused", "{refused}");
    assert!(refused["message"].as_str().unwrap().contains("đang chạy"));
    let argv = lab.root.join("other").join("argv.log");
    assert!(!argv.exists(), "nothing started");

    // Written just now, by a program that keeps no record.
    std::fs::remove_file(record).unwrap();
    age(&claude_file(&lab, ONE), Duration::from_secs(5));
    ask(&mut ws, "s2", &send).await;
    let refused = until(&mut ws, |m| m["commandId"] == "s2").await;
    assert_eq!(refused["type"], "refused", "{refused}");

    age(&claude_file(&lab, ONE), Duration::from_hours(1));
    ask(&mut ws, "s3", &send).await;
    let answer = until(&mut ws, |m| m["commandId"] == "s3").await;
    assert_eq!(answer["type"], "ack", "{answer}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_at_the_first_message_looks_in_the_folder_of_the_account() {
    let lab = Lab::new().await;
    let account = lab.account();
    let file = account.join(format!("projects/p/{ONE}.jsonl"));
    session_at(&file, &lab, "other");
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let take = json!({ "sessionId": ONE, "name": "Sóc" });
    let taken = request(&mut ws, "t", "sessions.take", take).await;
    let id = taken["data"]["id"].as_str().expect("an id").to_owned();
    let record = json!({ "pid": std::process::id(), "sessionId": ONE });
    put_record(&account.join("sessions/1.json"), record);

    let send = json!({ "type": "send", "id": id, "text": "ECHO tiếp" });
    ask(&mut ws, "s", &send).await;
    let answer = until(&mut ws, |m| m["commandId"] == "s").await;
    assert_eq!(answer["type"], "refused", "{answer}");
    assert!(!lab.root.join("other").join("argv.log").exists());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_still_runs_is_refused() {
    let lab = Lab::new().await;
    claude_session(&lab, ONE, "one");
    claude_session(&lab, TWO, "two");
    // One has a running process on record, the other was written just now.
    let record = json!({ "pid": std::process::id(), "sessionId": ONE });
    put_record(&lab.root.join("home/.claude/sessions/1.json"), record);
    age(&claude_file(&lab, TWO), Duration::from_secs(5));
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;

    let items = list(&mut ws, "l").await;
    assert!(items.iter().all(|item| item["live"] == true), "{items:?}");
    for (n, id) in [ONE, TWO].iter().enumerate() {
        let take = json!({ "sessionId": id, "name": "Sóc" });
        let refused = request(&mut ws, &format!("t{n}"), "sessions.take", take).await;
        assert_eq!(refused["type"], "refused", "{refused}");
        assert!(refused["message"].as_str().unwrap().contains("đang chạy"));
    }
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_taken_over_while_a_running_record_cannot_be_read() {
    let lab = Lab::new().await;
    claude_session(&lab, ONE, "one");
    // Half written by a process that runs: it may be this very session.
    let name = format!("home/.claude/sessions/{}.json", std::process::id());
    let record = lab.root.join(name);
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(&record, "{\"pid\":").unwrap();
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let take = json!({ "sessionId": ONE, "name": "Sóc" });
    let refused = request(&mut ws, "t", "sessions.take", take).await;
    assert_eq!(refused["type"], "refused", "{refused}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_apps_own_sessions_and_made_up_ids_are_not_offered() {
    let lab = Lab::new().await;
    claude_session(&lab, ONE, "project");
    let saved = json!({ "next": 2, "orchestras": [{ "id": "o1", "name": "Cáo",
        "folder": lab.root.join("project"), "look": 0, "session": ONE, "next": 1,
        "jobs": [], "chat": [] }] });
    put(
        &lab.root.join("home/.pixel-agents/orchestra.json"),
        &[saved],
    );
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    assert_eq!(list(&mut ws, "l").await, Vec::<Value>::new());
    for (n, id) in ["../../secret", TWO, "omp:../x"].iter().enumerate() {
        let params = json!({ "sessionId": id });
        let gone = request(&mut ws, &format!("r{n}"), "sessions.read", params).await;
        assert_eq!(gone["type"], "refused", "{gone}");
    }
    lab.end().await;
}

/// omp names the file "<time>_<id>"; the app keeps the id alone.
#[tokio::test(flavor = "multi_thread")]
async fn the_apps_own_omp_sessions_are_not_offered() {
    let lab = Lab::new().await;
    for (time, id) in [("2026-12-23T03-59-00-000Z", ONE), ("2026-12-23T04", TWO)] {
        let file = format!("home/.omp/agent/sessions/-p/{time}_{id}.jsonl");
        let header = json!({ "type": "session", "cwd": lab.root.join("project"), "title": id });
        put(&lab.root.join(file), &[header]);
    }
    let saved = json!({ "next": 2, "orchestras": [{ "id": "o1", "name": "Cáo",
        "folder": lab.root.join("project"), "look": 0, "session": ONE, "next": 1,
        "jobs": [], "chat": [], "engine": "omp" }] });
    put(
        &lab.root.join("home/.pixel-agents/orchestra.json"),
        &[saved],
    );
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let items = list(&mut ws, "l").await;
    let titles: Vec<&Value> = items.iter().map(|item| &item["title"]).collect();
    assert_eq!(titles, [TWO]);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_omp_session_is_read_but_not_taken_over() {
    let lab = Lab::new().await;
    let folder = lab.root.join("project");
    let message = |role: &str, content: Value| json!({ "type": "message", "message": { "role": role, "content": content } });
    put(
        &lab.root.join("home/.omp/agent/sessions/-p/2026_a.jsonl"),
        &[
            json!({ "type": "session", "cwd": folder, "title": "Việc omp" }),
            message("user", json!([{ "type": "text", "text": "làm đi" }])),
            message(
                "assistant",
                json!([{ "type": "toolCall", "name": "read",
                                          "arguments": { "path": "a.rs" } }]),
            ),
        ],
    );
    let mut ws = lab.connect().await;
    until(&mut ws, |m| m["type"] == "snapshot").await;
    let items = list(&mut ws, "l").await;
    assert_eq!(items[0]["engine"], "omp", "{items:?}");
    assert_eq!(items[0]["title"], "Việc omp");
    let id = items[0]["sessionId"].clone();
    let read = request(&mut ws, "r", "sessions.read", json!({ "sessionId": id })).await;
    assert_eq!(read["data"]["items"][1]["text"], "read a.rs", "{read}");
    let take = json!({ "sessionId": id, "name": "Sóc" });
    let refused = request(&mut ws, "t", "sessions.take", take).await;
    assert_eq!(refused["type"], "refused", "{refused}");
    lab.end().await;
}
