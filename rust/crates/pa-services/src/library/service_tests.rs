use std::sync::mpsc;
use std::time::Duration;

use pa_rpc::{Registry, RpcError, Service as _};
use serde_json::json;

use super::Library;

#[test]
fn resolve_proof_should_return_its_future_without_doing_the_lookup_inside_call() {
    let library = Library::new(Registry::new().hub());
    let returned = std::thread::scope(|scope| {
        // While the index is held, a lookup made inside `call` would block the RPC read loop.
        let held = library.state.proofs.hold_index();
        let (sent, received) = mpsc::channel();
        let library = &library;
        scope.spawn(move || {
            let _answer = library.call("resolveProof", json!({"proofId": "nope"}));
            let _ = sent.send(());
        });
        let returned = received.recv_timeout(Duration::from_secs(2)).is_ok();
        drop(held);
        returned
    });
    assert!(returned, "call() blocked on the proof lookup");
}

#[tokio::test]
async fn resolve_proof_should_answer_an_unknown_id_with_the_user_error() {
    let library = Library::new(Registry::new().hub());
    let answer = library
        .call("resolveProof", json!({"proofId": "nope"}))
        .await;
    assert!(
        matches!(&answer, Err(error) if error.to_string().contains("Không tìm thấy tệp minh chứng.")),
        "{answer:?}"
    );
}

#[tokio::test]
async fn handle_should_refuse_a_peer_without_a_generation_and_run_nothing() {
    let library = Library::new(Registry::new().hub());
    let msg = json!({"type": "librarySnapshotRequest", "requestId": "r1", "section": "skills"});
    let answer = library
        .call(
            "handle",
            json!({"socketId": "s1", "privileged": true, "msg": msg}),
        )
        .await;
    assert!(matches!(answer, Err(RpcError::NotConnected)), "{answer:?}");
    assert_eq!(library.tasks.len(), 0);
}
