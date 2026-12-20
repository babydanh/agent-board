//! TC-SLICE-10 (`FolderLock`), the generation hooks and the replica helpers.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use pa_rpc::{BoxFuture, Endpoint, Registry, RpcClient, RpcError, RpcServer, Secret, Service};
use serde_json::{Value, json};

use super::{
    FolderLock, LOCK_FILE, ReplicaCell, SliceHandles, call_node_with_replica, folder_state,
};

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pa-slices-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn tc_slice_10_two_shares_keep_one_file_until_the_last_drops() {
    let dir = temp_dir("two");
    let first = FolderLock::share(&dir).unwrap();
    let second = FolderLock::share(&dir).unwrap();
    drop(first);
    let after_first = dir.join(LOCK_FILE).exists();
    drop(second);
    assert_eq!((after_first, dir.join(LOCK_FILE).exists()), (true, false));
}

#[test]
fn tc_slice_10_lock_file_has_the_owner_descriptor_fields() {
    let dir = temp_dir("fields");
    let _share = FolderLock::share(&dir).unwrap();
    let text = std::fs::read_to_string(dir.join(LOCK_FILE)).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (
            value["pid"].as_u64(),
            value["processStartTime"].is_u64(),
            value["instanceNonce"]
                .as_str()
                .is_some_and(|n| !n.is_empty())
        ),
        (Some(u64::from(std::process::id())), true, true)
    );
}

#[tokio::test]
async fn tc_slice_10_a_panicking_holder_still_gives_its_share_back() {
    let dir = temp_dir("panic");
    let share = FolderLock::share(&dir).unwrap();
    let task = tokio::spawn(async move {
        let _held = share;
        panic!("close task failed");
    });
    assert!(task.await.is_err());
    assert!(!dir.join(LOCK_FILE).exists());
}

#[test]
fn tc_slice_10_a_file_of_a_dead_pid_is_reclaimed() {
    let dir = temp_dir("dead");
    let dead = json!({ "pid": 4_294_967_000_u64, "processStartTime": 1, "instanceNonce": "old" });
    std::fs::write(dir.join(LOCK_FILE), dead.to_string()).unwrap();
    let share = FolderLock::share(&dir).unwrap();
    let text = std::fs::read_to_string(dir.join(LOCK_FILE)).unwrap();
    drop(share);
    assert!(
        text.contains(&format!("\"pid\":{}", std::process::id())),
        "{text}"
    );
}

#[test]
fn tc_slice_10_a_file_of_another_live_holder_is_refused() {
    let dir = temp_dir("live");
    let other = json!({ "pid": std::process::id(), "processStartTime": 1, "instanceNonce": "someone-else" });
    std::fs::write(dir.join(LOCK_FILE), other.to_string()).unwrap();
    let error = FolderLock::share(&dir).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
}

#[test]
fn tc_slice_10_a_fresh_unparsable_file_is_refused() {
    let dir = temp_dir("torn-fresh");
    std::fs::write(dir.join(LOCK_FILE), "").unwrap();
    let error = FolderLock::share(&dir).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
}

#[test]
fn tc_slice_10_an_unparsable_file_older_than_the_torn_window_is_reclaimed() {
    let dir = temp_dir("torn-old");
    let path = dir.join(LOCK_FILE);
    std::fs::write(&path, "{\"pid\":").unwrap();
    let old = SystemTime::now() - Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let share = FolderLock::share(&dir).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    drop(share);
    assert!(
        text.contains(&format!("\"pid\":{}", std::process::id())),
        "{text}"
    );
}

#[test]
fn tc_slice_10_folder_state_never_removes_the_file_of_a_share_taken_meanwhile() {
    let dir = temp_dir("race");
    let stop = Arc::new(AtomicBool::new(false));
    let probers: Vec<_> = (0..8)
        .map(|_| {
            let (dir, stop) = (dir.clone(), Arc::clone(&stop));
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = folder_state(&dir);
                }
            })
        })
        .collect();
    let mut missing = 0;
    for _ in 0..2_000 {
        let share = FolderLock::share(&dir).unwrap();
        missing += usize::from(!dir.join(LOCK_FILE).exists());
        drop(share);
    }
    stop.store(true, Ordering::Relaxed);
    for prober in probers {
        prober.join().unwrap();
    }
    assert_eq!(missing, 0, "a held share lost its lock file");
}

#[test]
fn tc_slice_10_folder_state_is_live_then_closing_then_none() {
    let dir = temp_dir("state");
    let share = FolderLock::share(&dir).unwrap();
    let live = folder_state(&dir);
    share.closing();
    let closing = folder_state(&dir);
    drop(share);
    assert_eq!(
        (live, closing, folder_state(&dir)),
        ("live", "closing", "none")
    );
}

#[test]
fn tc_slice_10_folder_state_none_removes_this_hosts_stale_file() {
    let dir = temp_dir("stale");
    let share = FolderLock::share(&dir).unwrap();
    let own = std::fs::read(dir.join(LOCK_FILE)).unwrap();
    drop(share);
    // As if the removal had failed (a scanner held the file).
    std::fs::write(dir.join(LOCK_FILE), own).unwrap();
    assert_eq!(
        (folder_state(&dir), dir.join(LOCK_FILE).exists()),
        ("none", false)
    );
}

#[test]
fn tc_slice_10_folder_state_none_keeps_another_holders_file() {
    let dir = temp_dir("keep");
    let other = json!({ "pid": std::process::id(), "processStartTime": 1, "instanceNonce": "someone-else" });
    std::fs::write(dir.join(LOCK_FILE), other.to_string()).unwrap();
    assert_eq!(
        (folder_state(&dir), dir.join(LOCK_FILE).exists()),
        ("none", true)
    );
}

#[test]
fn handles_return_a_published_slice_by_type() {
    let mut handles = SliceHandles::default();
    handles.insert("runners", Arc::new(41_u32));
    assert_eq!(
        (
            handles.get::<u32>("runners").as_deref(),
            handles.get::<String>("runners")
        ),
        (Some(&41), None)
    );
}

#[tokio::test]
async fn tc_rpc_14_generation_hooks_run_once_per_generation() {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut handles = SliceHandles::default();
    let counted = Arc::clone(&runs);
    handles.on_generation_closed(Box::new(move |_generation| {
        counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }));
    let hooks = handles.into_hooks();
    hooks.close_generation(1).await;
    hooks.close_generation(1).await;
    hooks.close_generation(2).await;
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn close_generation_closes_a_slice_before_the_slices_it_requires() {
    // Slices register in dependency order; Node's host closes the squad before its work items.
    let order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut handles = SliceHandles::default();
    for name in ["workItems", "squad"] {
        handles.registering(name);
        let order = Arc::clone(&order);
        handles.on_generation_closed(Box::new(move |_| {
            order.lock().unwrap().push(name);
            Box::pin(async {})
        }));
    }
    handles.into_hooks().close_generation(1).await;
    assert_eq!(*order.lock().unwrap(), vec!["squad", "workItems"]);
}

#[tokio::test]
async fn close_generation_names_the_hooks_still_running() {
    let mut handles = SliceHandles::default();
    handles.registering("workItems");
    handles.on_generation_closed(Box::new(|_| {
        Box::pin(tokio::time::sleep(Duration::from_secs(5)))
    }));
    let hooks = handles.into_hooks();
    let waited = tokio::time::timeout(Duration::from_millis(50), hooks.close_generation(3)).await;
    assert_eq!(
        (waited.is_err(), hooks.running()),
        (true, vec!["workItems"])
    );
}

#[test]
fn replica_cell_keeps_only_newer_pairs() {
    let cell = ReplicaCell::default();
    let applied = [
        cell.apply(1, 5, "a"),
        cell.apply(1, 4, "b"),
        cell.apply(1, 5, "c"),
        cell.apply(2, 1, "d"),
    ];
    assert_eq!(
        (applied, cell.get().as_deref()),
        ([true, false, false, true], Some(&"d"))
    );
}

/// Node side: answers `{result, replica}`.
struct Node;

impl Service for Node {
    fn call(&self, _method: &str, _params: Value) -> BoxFuture<Result<Value, RpcError>> {
        Box::pin(async {
            Ok(json!({ "result": "opened", "replica": { "version": 3, "sessions": ["s1"] } }))
        })
    }
}

#[derive(serde::Deserialize, Debug, PartialEq)]
struct Sessions {
    sessions: Vec<String>,
}

#[tokio::test]
async fn call_node_with_replica_applies_the_replica_before_returning_the_result() {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let registry = Registry::new();
    let hub = registry.hub();
    let _server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let _client = RpcClient::connect_as(
        &endpoint,
        secret,
        Registry::new().with("node", Arc::new(Node)),
        4,
    )
    .await
    .unwrap();
    let cell = ReplicaCell::<Sessions>::default();
    let result = call_node_with_replica(
        &hub,
        "node.openChat",
        Value::Null,
        Duration::from_secs(5),
        &cell,
    )
    .await;
    assert_eq!(
        (
            result,
            cell.get().map(|s| s.sessions.clone()),
            cell.apply(4, 3, Sessions { sessions: vec![] })
        ),
        (Ok(json!("opened")), Some(vec!["s1".to_owned()]), false)
    );
}
