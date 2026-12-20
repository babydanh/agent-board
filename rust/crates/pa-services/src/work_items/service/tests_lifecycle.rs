//! The command lifecycle against the RPC peer (review of task 3.7, design §12b.2 and §12b.4.8):
//! a command runs up to its first await in arrival order, runs to its end when its caller goes away,
//! is awaited by the close, and nothing is saved once the close ended.

use std::sync::Arc;
use std::time::Duration;

use pa_protocol::messages::HerdrAgentStatus;
use serde_json::{Value, json};

use super::fake::{Fake, Fixture, PANE_A, REPO};

/// Waits (bounded) until `ready` holds.
async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..400 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("timed out waiting for {what}");
}

fn settings_with(f: &Fixture, max_parallel: u64) -> Value {
    let mut settings = f.svc.state()["settings"].clone();
    settings["maxParallel"] = json!(max_parallel);
    settings
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_should_take_effect_in_arrival_order_whatever_order_their_answers_are_awaited() {
    let f = Fixture::open().await;
    let (a, b) = (settings_with(&f, 3), settings_with(&f, 5));
    let first = f.svc.call(
        "setSettings",
        vec![json!({"requestId": "r-a", "settings": a})],
    );
    let second = f.svc.call(
        "setSettings",
        vec![json!({"requestId": "r-b", "settings": b})],
    );
    // The peer polls each call's future on a task of its own, in no set order.
    assert!(second.await.is_ok());
    assert!(first.await.is_ok());
    f.svc.settled().await;
    assert_eq!(f.svc.state()["settings"]["maxParallel"], 5);
    let saved = f
        .fake
        .d()
        .saves
        .last()
        .map(|file| file.settings.max_parallel);
    assert_eq!(saved, Some(5));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_whose_caller_went_away_should_still_run_to_its_end() {
    let f = Fixture::open().await;
    let settings = settings_with(&f, 7);
    // `Peer::close` aborts the call's future: here it is dropped before it was ever polled.
    drop(f.svc.call(
        "setSettings",
        vec![json!({"requestId": "r-gone", "settings": settings})],
    ));
    let fake = Arc::clone(&f.fake);
    until("the dropped command saved", move || {
        fake.d()
            .saves
            .last()
            .is_some_and(|file| file.settings.max_parallel == 7)
    })
    .await;
    assert_eq!(f.svc.state()["settings"]["maxParallel"], 7);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_close_should_wait_for_a_command_in_flight_and_nothing_should_be_saved_after_it() {
    let fake = Fake::new();
    fake.d().repos = vec![REPO.to_owned()];
    let f = Fixture::open_with(fake).await;
    let id = f
        .create(json!({"text": "Xong rồi", "assignee": {"kind": "claude"}, "repo": REPO}))
        .await;
    f.ok("mark", json!({"id": id, "verdict": "done"})).await;
    let (gate, _) = tokio::sync::watch::channel(false);
    f.fake.d().remove_gate = Some(gate.clone());
    // As the RPC peer runs a call: its future on a task of its own.
    let cancel = tokio::spawn(
        f.svc
            .call("cancel", vec![json!({"requestId": "r-cancel", "id": id})]),
    );
    let fake = Arc::clone(&f.fake);
    until("the worktree removal began", move || {
        fake.d().removes_started == 1
    })
    .await;
    let saves_at_dispose = f.fake.d().saves.len();
    f.svc.dispose();
    let svc = Arc::clone(&f.svc);
    let closed = tokio::spawn(async move { svc.idle().await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !closed.is_finished(),
        "the close ended while the cancel still waited on git"
    );
    gate.send_replace(true);
    assert!(closed.await.unwrap_or(false), "the last save failed");
    let saves_at_close = f.fake.d().saves.len();
    assert!(
        saves_at_close > saves_at_dispose,
        "the cancel's removal reached the disk before the close ended"
    );
    let _ = cancel.await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(f.fake.d().saves.len(), saves_at_close);
}

#[tokio::test]
async fn a_commit_after_the_close_ended_should_not_be_saved() {
    let f = Fixture::open().await;
    f.fake.add_pane(PANE_A, HerdrAgentStatus::Idle, None, None);
    let id = f
        .create(json!({"text": "Làm", "assignee": {"kind": "herdr", "paneId": PANE_A}}))
        .await;
    f.svc.dispose();
    assert!(f.svc.idle().await);
    let saves = f.fake.d().saves.len();
    let _ = f
        .svc
        .call(
            "note",
            vec![json!({"requestId": "r-late", "id": id, "text": "muộn"})],
        )
        .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(f.fake.d().saves.len(), saves);
}

#[tokio::test]
async fn the_state_should_read_its_version_under_the_same_lock_as_its_content() {
    let f = Fixture::open().await;
    let svc = Arc::clone(&f.svc);
    let state = f.svc.state_with(move || {
        // A commit between the two reads would publish a newer version than the content read.
        assert!(
            svc.st.try_lock().is_err(),
            "the version was read outside the state lock"
        );
        41
    });
    assert_eq!(state["version"], 41);
    assert!(state["message"].is_object());
}
