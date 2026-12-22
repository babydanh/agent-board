//! The engine end to end over a temp home: what each request answers, in order.

use std::sync::Arc;

use pa_rpc::Hub;
use serde_json::{Value, json};

use crate::ledger::{Ledger, LedgerSettings};

use super::engine::{EngineDeps, ProjectsEngine};
use super::engine_fakes::{FakePorts, FakeSink};
use super::test_support::TempDir;

fn engine(home: &TempDir, with_ledger: bool) -> ProjectsEngine {
    let ledger = with_ledger.then(|| {
        let settings = LedgerSettings {
            home: Some(home.path().to_path_buf()),
            ..LedgerSettings::default()
        };
        Arc::new(Ledger::new(Hub::default(), &settings))
    });
    ProjectsEngine::new(
        home.path(),
        EngineDeps {
            ledger,
            ..EngineDeps::default()
        },
    )
}

async fn ask(engine: &ProjectsEngine, ports: &FakePorts, msg: Value) -> Vec<Value> {
    let sink = FakeSink::default();
    engine.handle(ports, msg, &sink).await;
    sink.replies()
}

fn kinds(replies: &[Value]) -> Vec<&str> {
    replies
        .iter()
        .map(|reply| reply["type"].as_str().unwrap_or_default())
        .collect()
}

#[tokio::test]
async fn other_messages_should_not_be_claimed() {
    let home = TempDir::new("engine-other");
    let replies = ask(
        &engine(&home, true),
        &FakePorts::default(),
        json!({ "type": "agentsRequest" }),
    )
    .await;
    assert_eq!(replies, Vec::<Value>::new());
}

#[tokio::test]
async fn without_a_ledger_tree_and_session_requests_should_fail_as_node_does() {
    let home = TempDir::new("engine-no-ledger");
    let engine = engine(&home, false);
    let ports = FakePorts::default();
    let tree = ask(
        &engine,
        &ports,
        json!({ "type": "projectTreeRequest", "requestId": "r1" }),
    )
    .await;
    assert_eq!(
        tree,
        [
            json!({ "type": "projectCommandResult", "requestId": "r1", "command": "create", "ok": false,
        "reason": "Không thể tải cây Project vì dữ liệu phiên chưa được kết nối." })
        ]
    );
    let stop = ask(
        &engine,
        &ports,
        json!({ "type": "projectSessionStop", "requestId": "r2", "sessionId": "s" }),
    )
    .await;
    assert_eq!(stop[0]["reason"], "Sổ hoạt động chưa được kết nối.");
    let image = json!({ "type": "projectImageSave", "requestId": "r3", "mediaType": "image/png", "dataBase64": "aGk=", "machine": "m1" });
    let saved = ask(&engine, &ports, image).await;
    assert_eq!(
        (saved[0]["command"].clone(), saved[0]["reason"].clone()),
        (
            json!("imageSave"),
            json!("Chưa nối được tới máy cloud để gửi ảnh.")
        )
    );
}

#[tokio::test]
async fn node_commands_should_answer_then_send_a_fresh_tree() {
    let home = TempDir::new("engine-nodes");
    let folder = home.join(&["work"]);
    std::fs::create_dir_all(&folder).unwrap();
    let engine = engine(&home, true);
    let ports = FakePorts::default();
    let create = json!({ "type": "projectNodeCreate", "requestId": "r1", "kind": "project", "name": "Giải đấu", "path": folder });
    let replies = ask(&engine, &ports, create).await;
    assert_eq!(replies[0]["type"], "projectCommandResult");
    assert_eq!(
        (replies[0]["command"].clone(), replies[0]["ok"].clone()),
        (json!("create"), json!(true))
    );
    let project_id = replies[0]["nodeId"].as_str().unwrap().to_owned();
    let last = replies.last().unwrap();
    assert_eq!(
        (last["type"].clone(), last["requestId"].clone()),
        (json!("projectTreeSnapshot"), json!("r1"))
    );
    assert!(last.get("partial").is_none());
    let nodes = last["nodes"].as_array().unwrap();
    assert!(
        nodes
            .iter()
            .any(|node| node["id"] == project_id.as_str() && node["kind"] == "project")
    );
    assert!(nodes.iter().any(|node| node["kind"] == "folder"));
    let rename =
        json!({ "type": "projectNodeUpdate", "requestId": "r2", "nodeId": "ghost", "name": "x" });
    let replies = ask(&engine, &ports, rename).await;
    assert_eq!(
        replies,
        [
            json!({ "type": "projectCommandResult", "requestId": "r2", "command": "update", "ok": false,
        "nodeId": "ghost", "reason": "Không tìm thấy mục cần đổi tên." })
        ]
    );
    let tree = ask(
        &engine,
        &ports,
        json!({ "type": "projectTreeRequest", "requestId": "r3" }),
    )
    .await;
    assert_eq!(kinds(&tree).last(), Some(&"projectTreeSnapshot"));
    let nodes = engine.session_nodes(&ports).await.unwrap();
    assert!(nodes.iter().any(|node| node["kind"] == "folder"));
}

#[tokio::test]
async fn settings_and_stopped_requests_should_answer_with_their_own_shapes() {
    let home = TempDir::new("engine-settings");
    let engine = engine(&home, true);
    let ports = FakePorts::default();
    let create =
        json!({ "type": "projectNodeCreate", "requestId": "r1", "kind": "project", "name": "P" });
    let project_id = ask(&engine, &ports, create).await[0]["nodeId"]
        .as_str()
        .unwrap()
        .to_owned();
    let set = json!({ "type": "projectSettingsSet", "requestId": "r2", "nodeId": project_id, "scope": "project", "field": "maxParallel", "value": 5 });
    assert_eq!(
        ask(&engine, &ports, set).await,
        [
            json!({ "type": "projectCommandResult", "requestId": "r2", "command": "settingsSet", "ok": true })
        ]
    );
    let read = json!({ "type": "projectSettingsRequest", "requestId": "r3", "nodeId": project_id });
    let reply = ask(&engine, &ports, read).await.remove(0);
    assert_eq!(
        (
            reply["values"]["maxParallel"].clone(),
            reply["sources"]["maxParallel"].clone()
        ),
        (json!(5), json!("project"))
    );
    assert_eq!(reply["nodeId"], project_id.as_str());
    let bad = json!({ "type": "projectSettingsSet", "requestId": "r4", "nodeId": project_id, "scope": "project", "field": "maxParallel", "value": 99 });
    assert_eq!(
        ask(&engine, &ports, bad).await[0]["reason"],
        "Giá trị cài đặt không hợp lệ."
    );
    let stopped = ask(
        &engine,
        &ports,
        json!({ "type": "projectStoppedRequest", "requestId": "r5" }),
    )
    .await;
    assert_eq!(
        stopped,
        [
            json!({ "type": "projectStoppedPage", "requestId": "r5", "ok": true, "items": [], "total": 0 })
        ]
    );
}

#[tokio::test]
async fn a_session_start_should_report_progress_answer_then_send_the_tree() {
    let home = TempDir::new("engine-start");
    let folder = home.join(&["plain"]);
    std::fs::create_dir_all(&folder).unwrap();
    let engine = engine(&home, true);
    let ports = FakePorts::default();
    let create = json!({ "type": "projectNodeCreate", "requestId": "r1", "kind": "project", "name": "P", "path": folder });
    let tree = ask(&engine, &ports, create).await;
    let nodes = tree.last().unwrap()["nodes"].as_array().unwrap().clone();
    let folder_id = nodes.iter().find(|node| node["kind"] == "folder").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let start = json!({ "type": "projectSessionStart", "requestId": "r2", "nodeId": folder_id, "engine": "omp",
        "worktree": "shared", "taskName": "Việc", "initialPrompt": "" });
    let replies = ask(&engine, &ports, start).await;
    assert_eq!(
        replies[0],
        json!({ "type": "projectSessionProgress", "requestId": "r2", "stage": "launch" })
    );
    assert_eq!(replies[1]["type"], "projectSessionStartResult");
    assert_eq!(
        (replies[1]["ok"].clone(), replies[1]["sessionId"].clone()),
        (json!(true), json!("board-session-1"))
    );
    assert_eq!(kinds(&replies).last(), Some(&"projectTreeSnapshot"));
    assert_eq!(ports.opened.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_image_should_be_saved_under_the_homes_attachments() {
    let home = TempDir::new("engine-image");
    let engine = engine(&home, false);
    let image = json!({ "type": "projectImageSave", "requestId": "r1", "mediaType": "image/webp", "dataBase64": "aGk=" });
    let reply = ask(&engine, &FakePorts::default(), image).await.remove(0);
    assert_eq!(reply["type"], "projectImageSaved");
    let path = reply["path"].as_str().unwrap();
    assert!(
        path.starts_with(&home.join(&[".pixel-agents", "attachments"])),
        "{path}"
    );
    let extension = std::path::Path::new(path).extension();
    assert!(extension.is_some_and(|ext| ext == "webp"), "{path}");
}
