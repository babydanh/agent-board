//! "Dọn thợ đã xong" over a real socket: looking removes nobody, and only who is done goes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};

fn git(dir: &std::path::Path, args: &[&str]) {
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let mut git = std::process::Command::new("git");
    let done = git.arg("-C").arg(dir).args(who).args(args).output();
    assert!(done.unwrap().status.success(), "git {args:?}");
}

async fn call(ws: &mut Ws, id: &str, command: Value) -> Value {
    ask(ws, id, &command).await;
    until(ws, |m| m["commandId"] == id).await
}

async fn crew(ws: &mut Ws, id: &str, params: Value) -> Value {
    call(ws, id, json!({ "type": "tidy.crew", "params": params })).await["data"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_workers_that_are_done_go_and_the_others_say_why() {
    let lab = Lab::new().await;
    let project = lab.root.join("project");
    git(&project, &["init", "-q", "-b", "main"]);
    git(&project, &["commit", "-qm", "start", "--allow-empty"]);
    // The stand-in for Claude Code writes its notes where it works.
    std::fs::write(project.join(".git/info/exclude"), "*.log\n").unwrap();
    let mut ws = lab.with_conductor().await;
    // With a second project there is one above both, and a project has workers.
    let folder = lab.root.join("dist");
    let two = json!({ "type": "create", "name": "Hai", "folder": folder });
    assert_eq!(call(&mut ws, "two", two).await["type"], "ack");
    for name in ["Web", "App", "Hỏng", "Trang"] {
        let hired = call(
            &mut ws,
            name,
            json!({ "type": "hire", "id": "o1", "name": name }),
        );
        assert_eq!(hired.await["type"], "ack", "{name}");
    }
    let all = crew(&mut ws, "look", json!({ "go": false })).await;
    assert_eq!(all["gone"], json!([]));
    let kept = all["kept"].as_array().unwrap().clone();
    let id = |name: &str| {
        let one = kept.iter().find(|one| one["name"] == name).unwrap();
        assert_eq!(one["reason"], "Chưa làm việc nào");
        one["id"].as_str().unwrap().to_owned()
    };
    let page = lab.root.join("page.jsonl");
    let block =
        "```lavish\n{\"file\":\"a.html\",\"title\":\"Hai bản\",\"question\":\"Lấy bản nào?\"}\n```";
    let said = json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": format!("Đã vẽ.\n{block}") }] } });
    let over = json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" });
    std::fs::write(&page, format!("{said}\n{over}")).unwrap();
    let page = format!("REPLAY {}", page.display());
    for (name, text) in [
        ("Web", "ECHO xong"),
        ("Hỏng", "CRASH"),
        ("Trang", page.as_str()),
    ] {
        let worker = id(name);
        let send = json!({ "type": "send", "id": worker, "text": text });
        assert_eq!(call(&mut ws, "send", send).await["type"], "ack");
        until(&mut ws, |m| {
            let one = &m["orchestra"];
            one["id"] == worker.as_str()
                && one["state"] != "running"
                && one["chat"].as_array().is_some_and(|chat| chat.len() > 1)
        })
        .await;
    }
    let other = crew(&mut ws, "none", json!({ "id": "o2", "go": true })).await;
    assert_eq!(other, json!({ "gone": [], "kept": [] }));
    for go in [false, true] {
        let done = crew(&mut ws, "crew", json!({ "id": "o1", "go": go })).await;
        assert_eq!(
            done["gone"],
            json!([{ "id": id("Web"), "name": "Web" }]),
            "{done}"
        );
        let kept = done["kept"].as_array().unwrap();
        assert_eq!(kept.len(), 3, "{done}");
        // What it asked is still on the desk.
        let waits = json!({ "id": id("Trang"), "name": "Trang", "reason": "Đang chờ bạn trả lời" });
        assert!(kept.contains(&waits), "{done}");
    }
    let after = crew(&mut ws, "after", json!({ "go": true })).await;
    assert_eq!(after["gone"], json!([]), "{after}");
    assert!(after.to_string().contains("Lượt cuối bị lỗi"), "{after}");
    lab.end().await;
}
