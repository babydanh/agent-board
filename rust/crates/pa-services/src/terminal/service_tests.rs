use pa_rpc::{Registry, RpcError, Service as _};
use serde_json::json;

use super::{Terminal, order_key};

#[tokio::test]
async fn create_should_refuse_a_peer_without_a_generation_and_spawn_nothing() {
    let terminal = Terminal::new(Registry::new().hub());
    let answer = terminal
        .call("create", json!({"id": 1, "serial": "n1", "file": "x", "args": [], "cwd": ".", "env": {}, "cols": 80, "rows": 24}))
        .await;
    assert!(matches!(answer, Err(RpcError::NotConnected)), "{answer:?}");
}

#[test]
fn order_key_should_key_create_write_and_resize_by_their_terminal_id() {
    let keys: Vec<_> = ["create", "write", "resize"]
        .iter()
        .map(|method| order_key(method, &json!({"id": 7, "serial": "n1"})))
        .collect();
    assert_eq!(keys, vec![Some("7".to_owned()); 3]);
}

#[test]
fn order_key_should_leave_dispose_snapshot_and_list_unordered() {
    let keys: Vec<_> = ["dispose", "snapshot", "list", "disposeAll"]
        .iter()
        .map(|method| order_key(method, &json!({"id": 7, "serial": "n1"})))
        .collect();
    assert_eq!(keys, vec![None; 4]);
}
