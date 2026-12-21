//! TC-FOLLOW-01..05: a Rust follower against a Rust owner over the real pipe
//! (`companyFollowerProxy.ts`, `openFollowerCompanyHost`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::*;
use crate::company::broker::{BrokerServer, Handler};
use crate::company::core::Env;
use crate::company::folder::Folder;
use crate::company::host::Host;

const UNKNOWN_SESSION: &str = "0b9c7a52-5b35-4b52-9d1c-2f6a4c3a8e11";

struct Owner {
    folder: Arc<Folder>,
    host: Arc<Host>,
    namespace: PathBuf,
    server: Option<BrokerServer>,
}

fn owner(name: &str) -> Owner {
    let root = std::env::temp_dir().join(format!("pa-follow-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = root.join("work");
    std::fs::create_dir_all(&workspace).expect("workspace");
    let home = root.join("home");
    let folder = Arc::new(Folder::open(&home, &workspace.to_string_lossy()).expect("open"));
    let namespace = PathBuf::from(folder.namespace_dir());
    let (endpoint, nonce) = owner_channel(&namespace).expect("descriptor");
    let host = Arc::new(Host::default());
    let (f, h, dist) = (Arc::clone(&folder), Arc::clone(&host), root.join("dist"));
    let handler: Handler = Arc::new(move |command: String, params: Value| {
        let (f, h, home, dist) = (Arc::clone(&f), Arc::clone(&h), home.clone(), dist.clone());
        Box::pin(async move {
            let env = Env {
                dist_dir: &dist,
                home: &home,
            };
            h.answer(&f, env, &command, &params).await
        })
    });
    let server = BrokerServer::serve(&endpoint, &nonce, handler).expect("serve");
    Owner {
        folder,
        host,
        namespace,
        server: Some(server),
    }
}

type Seen = Arc<std::sync::Mutex<Vec<Value>>>;

fn sink() -> (Sink, Seen) {
    let seen: Seen = Arc::default();
    let into = Arc::clone(&seen);
    (
        Arc::new(move |message: &Value| into.lock().expect("seen").push(message.clone())),
        seen,
    )
}

fn msg(value: Value) -> Map<String, Value> {
    let Value::Object(map) = value else {
        panic!("object");
    };
    map
}

fn listing(dir: &std::path::Path) -> Vec<(String, u64)> {
    let mut entries: Vec<(String, u64)> = std::fs::read_dir(dir)
        .expect("namespace")
        .filter_map(Result::ok)
        .map(|e| {
            let len = e.metadata().map_or(0, |m| m.len());
            (e.file_name().to_string_lossy().into_owned(), len)
        })
        .collect();
    entries.sort();
    entries
}

/// TC-FOLLOW-01: the follower reads the owner's projection and sends its commands to the
/// owner; it writes nothing in the folder's namespace.
#[tokio::test]
async fn a_follower_reads_and_commands_through_the_owner() {
    let o = owner("reads");
    let before = listing(&o.namespace);
    let (sink, _) = sink();
    let follower = Follower::start(&o.folder.path, &o.namespace, sink)
        .await
        .expect("follow");
    assert_eq!(follower.snapshot(), Some(o.folder.snapshot()));
    let snapshot = follower
        .run("companySnapshotRequest", &msg(json!({})), Some("r1"))
        .await
        .expect("snapshot");
    assert_eq!(
        snapshot,
        vec![
            json!({ "type": "companySnapshot", "requestId": "r1", "snapshot": o.folder.snapshot(), "workspacePath": o.folder.path })
        ]
    );
    let listed = follower
        .run("companyOmpSessionsRequest", &msg(json!({})), Some("r2"))
        .await
        .expect("list");
    assert_eq!(
        listed,
        vec![
            json!({ "type": "companyOmpSessions", "requestId": "r2", "folder": o.folder.path, "sessions": [] })
        ]
    );
    let rename = msg(json!({ "sessionId": UNKNOWN_SESSION, "name": "x" }));
    let refused = follower
        .run("companySessionRename", &rename, Some("r3"))
        .await
        .expect_err("unknown session");
    assert_eq!(refused.code, "company_session_not_found");
    let empty = msg(json!({ "sessionId": UNKNOWN_SESSION, "name": " " }));
    let invalid = follower
        .run("companySessionRename", &empty, Some("r4"))
        .await
        .expect_err("checked here");
    assert_eq!(invalid.code, "invalid_session_rename");
    assert_eq!(listing(&o.namespace), before, "a follower writes nothing");
}

/// TC-FOLLOW-01: the terminal plane goes through the owner's claims and leases.
#[tokio::test]
async fn terminal_commands_go_through_the_owner() {
    let o = owner("terminal");
    let (sink, _) = sink();
    let follower = Follower::start(&o.folder.path, &o.namespace, sink)
        .await
        .expect("follow");
    let attach = msg(json!({ "sessionId": UNKNOWN_SESSION, "runEpoch": 1 }));
    let not_live = follower
        .run("terminalAttach", &attach, Some("r1"))
        .await
        .expect_err("no run");
    assert_eq!(not_live.code, "company_terminal_session_not_live");
    let input =
        msg(json!({ "sessionId": UNKNOWN_SESSION, "runEpoch": 1, "data": "x", "leaseId": "l" }));
    let denied = follower
        .run("terminalInput", &input, Some("r2"))
        .await
        .expect_err("no lease");
    assert_eq!(denied.code, "company_terminal_lease_denied");
    let bad = msg(json!({ "sessionId": UNKNOWN_SESSION, "runEpoch": 1, "leaseId": "l" }));
    let invalid = follower
        .run("terminalResize", &bad, Some("r3"))
        .await
        .expect_err("no size");
    assert_eq!(invalid.code, "invalid_terminal_resize");
}

/// TC-FOLLOW-02: the owner's board-wide frames reach this board's sink, tagged with the folder.
#[tokio::test]
async fn owner_events_reach_the_board_tagged_with_the_folder() {
    let o = owner("events");
    let (sink, seen) = sink();
    let _follower = Follower::start(&o.folder.path, &o.namespace, sink)
        .await
        .expect("follow");
    o.host
        .publish(&json!({ "type": "companyStateChanged", "revision": 7 }));
    o.host.publish(
        &json!({ "type": "terminalData", "sessionId": "s", "runEpoch": 1, "seq": 1, "data": "" }),
    );
    for _ in 0..40 {
        if !seen.lock().expect("seen").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(EVENT_POLL_INTERVAL * 2).await;
    let seen = seen.lock().expect("seen").clone();
    assert_eq!(
        seen,
        vec![
            json!({ "type": "companyStateChanged", "revision": 7, "workspacePath": o.folder.path })
        ]
    );
}

/// TC-FOLLOW-06: terminal frames stay untagged (`workspaceRegistry.ts` tags only folder frames).
#[test]
fn only_folder_frames_are_tagged() {
    let state = json!({ "type": "companyStateChanged", "revision": 1 });
    let data =
        json!({ "type": "terminalData", "sessionId": "s", "runEpoch": 1, "seq": 1, "data": "x" });
    assert_eq!(
        super::tagged(state, "C:/w"),
        json!({ "type": "companyStateChanged", "revision": 1, "workspacePath": "C:/w" })
    );
    assert_eq!(super::tagged(data.clone(), "C:/w"), data);
}

/// TC-FOLLOW-03: a lost owner is reported, never replaced; the last projection stays.
#[tokio::test]
async fn a_lost_owner_is_reported_and_never_replaced() {
    let mut o = owner("lost");
    let (sink, _) = sink();
    let follower = Follower::start(&o.folder.path, &o.namespace, sink)
        .await
        .expect("follow");
    o.server = None;
    let rename = msg(json!({ "sessionId": UNKNOWN_SESSION, "name": "x" }));
    let lost = follower
        .run("companySessionRename", &rename, Some("r1"))
        .await
        .expect_err("owner gone");
    assert_eq!(lost.code, "company_owner_unavailable");
    assert_eq!(follower.snapshot(), Some(o.folder.snapshot()));
    let nowhere = std::env::temp_dir().join(format!("pa-follow-none-{}", std::process::id()));
    let (sink, _) = super::tests::sink();
    let refused = Follower::start("C:/nowhere", &nowhere, sink)
        .await
        .expect_err("no descriptor");
    assert_eq!(refused.code, "company_owner_unavailable");
}

/// TC-FOLLOW-04: leaving gives the owner its subscription back; the owner's work stays.
#[tokio::test]
async fn dispose_leaves_the_owner_and_stops_commands() {
    let o = owner("leave");
    let (sink, _) = sink();
    let follower = Follower::start(&o.folder.path, &o.namespace, sink)
        .await
        .expect("follow");
    assert_eq!(o.host.subscribers(), 1);
    follower.dispose().await;
    assert_eq!(o.host.subscribers(), 0);
    let after = follower
        .run("companySnapshotRequest", &msg(json!({})), Some("r1"))
        .await;
    assert!(after.is_ok(), "a read answers from the last projection");
    let rename = msg(json!({ "sessionId": UNKNOWN_SESSION, "name": "x" }));
    let closed = follower
        .run("companySessionRename", &rename, Some("r2"))
        .await
        .expect_err("closed");
    assert_eq!(closed.code, "company_owner_unavailable");
}

/// TC-FOLLOW-05: one follower per folder however many opens race; forgetting disposes it.
#[tokio::test]
async fn one_follower_per_folder() {
    let o = owner("once");
    let followers = Arc::new(Followers::default());
    let (sink, _) = sink();
    let (a, b) = tokio::join!(
        followers.follow(&o.folder.path, &o.namespace, Arc::clone(&sink)),
        followers.follow(&o.folder.path, &o.namespace, Arc::clone(&sink)),
    );
    let (a, b) = (a.expect("a"), b.expect("b"));
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(o.host.subscribers(), 1);
    assert!(followers.get(&o.folder.path).is_some());
    assert!(followers.forget(&o.folder.path).await);
    assert!(followers.get(&o.folder.path).is_none());
    assert_eq!(o.host.subscribers(), 0);
}

/// TC-FOLLOW-08: what Node's follower serves from the folder's own disk (files, artifacts,
/// attachments, the session log) is served here too; work items and squads have no follower
/// half and answer Node's refusal.
#[tokio::test]
async fn a_follower_reads_the_folder_from_disk() {
    let o = owner("local");
    std::fs::write(
        std::path::Path::new(&o.folder.path).join("note.txt"),
        "xin chào",
    )
    .expect("file");
    let (sink, _) = sink();
    let follower = Follower::start(&o.folder.path, &o.namespace, sink)
        .await
        .expect("follow");
    let listed = follower
        .run(
            "companyFileListRequest",
            &msg(json!({ "path": "" })),
            Some("r1"),
        )
        .await
        .expect("list");
    assert_eq!(listed[0]["type"], "companyFileList");
    assert!(
        listed[0]["entries"].to_string().contains("note.txt"),
        "{listed:?}"
    );
    let read = follower
        .run(
            "companyFileReadRequest",
            &msg(json!({ "path": "note.txt" })),
            Some("r2"),
        )
        .await
        .expect("read");
    assert_eq!(read[0]["type"], "companyFileRead");
    let uploaded = follower
        .run(
            "companyAttachmentUpload",
            &msg(json!({ "fileName": "a.txt", "mediaType": "text/plain", "dataBase64": "aGk=" })),
            Some("r3"),
        )
        .await
        .expect("upload");
    let artifact = uploaded[0]["attachment"]["artifactId"]
        .as_str()
        .expect("id")
        .to_owned();
    let page = follower
        .run(
            "companyArtifactRequest",
            &msg(json!({ "artifactId": artifact })),
            Some("r4"),
        )
        .await
        .expect("artifact");
    assert_eq!(page[0]["type"], "companyArtifactPage");
    let log = follower
        .run(
            "companySessionLogRequest",
            &msg(json!({ "sessionId": UNKNOWN_SESSION })),
            Some("r5"),
        )
        .await
        .expect("log");
    assert_eq!(log[0]["type"], "companySessionLog");
    assert_eq!(log[0]["entries"], json!([]));
    let work = follower
        .run("companyWorkItemCreate", &msg(json!({})), Some("r6"))
        .await
        .expect_err("no follower half");
    assert_eq!(work.code, "company_unavailable");
    assert_eq!(
        work.message.as_deref(),
        Some("Thư mục này chưa sẵn sàng để giao việc.")
    );
    let squad = follower
        .run("companySquadRequest", &msg(json!({})), Some("r7"))
        .await
        .expect_err("no follower half");
    assert_eq!(
        squad.message.as_deref(),
        Some("Thư mục này chưa sẵn sàng để giao cho đội.")
    );
}

/// A scripted owner: its attach answer is slow, and from the moment it took the attach its
/// event buffer holds one live frame of the session (what the PTY wrote after the replay).
fn slow_attach_owner(name: &str) -> (PathBuf, BrokerServer) {
    let namespace = std::env::temp_dir().join(format!("pa-follow-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&namespace);
    std::fs::create_dir_all(&namespace).expect("namespace");
    let nonce = "0123456789abcdef0123456789abcdef";
    let descriptor =
        json!({ "pid": std::process::id(), "instanceNonce": nonce, "brokerEndpoint": null });
    std::fs::write(
        namespace.join(crate::company::ownership::DESCRIPTOR_FILE),
        descriptor.to_string(),
    )
    .expect("descriptor");
    let endpoint =
        broker::endpoint_for(&broker::socket_dir().expect("dir"), nonce).expect("endpoint");
    let attached = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let handler: Handler = Arc::new(move |command: String, _params: Value| {
        let attached = Arc::clone(&attached);
        Box::pin(async move {
            use std::sync::atomic::Ordering::SeqCst;
            match command.as_str() {
                "company.snapshot" => Ok(json!({ "snapshot": { "revision": 1 } })),
                "terminal.attach" => {
                    attached.store(1, SeqCst);
                    tokio::time::sleep(EVENT_POLL_INTERVAL * 3).await;
                    Ok(json!({ "leaseId": "L1", "cols": 120, "rows": 32,
                               "replay": { "seq": 1, "data": "a" } }))
                }
                "company.events.drain"
                    if attached.compare_exchange(1, 2, SeqCst, SeqCst).is_ok() =>
                {
                    Ok(
                        json!({ "messages": [ { "type": "terminalData", "sessionId": "s1",
                                               "runEpoch": 1, "seq": 2, "data": "b" } ] }),
                    )
                }
                "company.events.drain" => Ok(json!({ "messages": [] })),
                _ => Ok(json!({})),
            }
        })
    });
    let server = BrokerServer::serve(&endpoint, nonce, handler).expect("serve");
    (namespace, server)
}

/// TC-FOLLOW-09: a followed attach's reply (which grants the socket's egress lease) reaches the
/// socket before any live frame of that session the drain poll brings; a frame first would be
/// dropped by the gate and the viewer would miss output written after the replay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_followed_attach_reply_precedes_the_live_frames() {
    let (namespace, _server) = slow_attach_owner("attach-order");
    let order: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let into = Arc::clone(&order);
    let sink: Sink = Arc::new(move |message: &Value| {
        let kind = message["type"].as_str().unwrap_or_default();
        into.lock().expect("order").push(kind.to_owned());
    });
    let follower = Follower::start("C:/followed", &namespace, sink)
        .await
        .expect("follow");
    let attach = msg(json!({ "sessionId": "s1", "runEpoch": 1 }));
    let into = Arc::clone(&order);
    let deliver = move |ran: Result<Vec<Value>, Failure>| {
        for reply in ran.expect("attach") {
            let kind = reply["type"].as_str().unwrap_or_default().to_owned();
            into.lock().expect("order").push(kind);
        }
    };
    follower
        .run_and_deliver("terminalAttach", &attach, Some("r1"), deliver)
        .await;
    for _ in 0..40 {
        if order.lock().expect("order").len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        order.lock().expect("order").clone(),
        ["terminalAttached", "terminalSnapshot", "terminalData"]
    );
    follower.dispose().await;
}
