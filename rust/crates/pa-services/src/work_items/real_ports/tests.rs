//! Settle frames of one folder: in seq order on the wire, and the resync's share of them.

use std::time::Duration;

use pa_domain::company::work_items::worktree::CommandPlan;
use pa_rpc::{Endpoint, Hub, Registry, RpcClient, RpcServer, Secret};
use serde_json::{Value, json};

use super::{COMMAND_OUTPUT_MAX_BYTES, RealPorts, run_command};
use crate::work_items::Deps;
use crate::work_items::instance::StartInput;
use crate::work_items::ports::Ports as _;

fn input() -> StartInput {
    StartInput {
        workspace_path: "/work/folder".to_owned(),
        herdr: false,
        prepare_worktree: false,
        replica: Value::Null,
    }
}

fn deps() -> Deps {
    Deps {
        herdr: None,
        ledger: None,
        runners: None,
    }
}

fn seqs(frames: &Value) -> Vec<u64> {
    frames
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|frame| frame["seq"].as_u64())
        .collect()
}

/// A served hub with a Node client of `generation` connected to it.
async fn connected(generation: u64) -> (RpcServer, Hub, RpcClient) {
    let registry = Registry::new();
    let hub = registry.hub();
    let endpoint = Endpoint::fresh().expect("an endpoint");
    let secret = Secret::generate().expect("a secret");
    let server = RpcServer::serve(&endpoint, secret.clone(), registry).expect("serve");
    let client = RpcClient::connect_as(&endpoint, secret, Registry::new(), generation)
        .await
        .expect("connect");
    for _ in 0..400 {
        if hub.generation() == Some(generation) {
            return (server, hub, client);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the client never attached");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settle_frames_should_reach_the_peer_in_seq_order() {
    let (_server, hub, mut client) = connected(7).await;
    let ports = RealPorts::new(hub, deps(), 7, "C:/ns", &input());
    let settling = std::sync::Arc::clone(&ports);
    // Settles happen on the runtime's workers (commands, passes, judge turns).
    tokio::spawn(async move {
        for n in 0..64 {
            settling.item_settled(json!({ "id": n }));
        }
    })
    .await
    .expect("the settling task");
    let mut heard = Vec::new();
    while heard.len() < 64 {
        let note = tokio::time::timeout(Duration::from_secs(10), client.next_notification())
            .await
            .expect("a settle frame in time")
            .expect("the connection is open");
        if note.method == "workItems.itemSettled" {
            heard.push(note.params["seq"].as_u64().unwrap_or(0));
        }
    }
    assert_eq!(heard, (1..=64).collect::<Vec<u64>>());
    drop(ports);
}

#[tokio::test]
async fn the_resync_should_answer_only_the_frames_after_the_one_named_and_within_its_budget() {
    let ports = RealPorts::new(Registry::new().hub(), deps(), 1, "C:/ns", &input());
    for n in 1..=5 {
        ports.item_settled(json!({ "id": n, "text": "x".repeat(100) }));
    }
    let (newer, more) = ports.settled_frames(2, usize::MAX);
    assert_eq!(seqs(&newer), vec![3, 4, 5]);
    assert!(!more);
    let one = serde_json::to_string(&newer[0]).map_or(0, |text| text.len());
    let (first, more) = ports.settled_frames(0, one * 2 + 1);
    assert_eq!(seqs(&first), vec![1, 2]);
    assert!(more, "the rest is asked for again");
    // A frame bigger than the budget still goes, alone.
    let (alone, more) = ports.settled_frames(0, 1);
    assert_eq!(seqs(&alone), vec![1]);
    assert!(more);
}
/// Not a test: the child the output cap test runs (this binary again), printing 3 MiB.
#[test]
#[ignore = "helper process of command_output_past_the_cap_should_end_the_command_as_node_max_buffer_does"]
fn print_three_mib_helper() {
    use std::io::Write as _;
    let line = "x".repeat(1023) + "\n";
    let mut out = std::io::stdout().lock();
    for _ in 0..3 * 1024 {
        if out.write_all(line.as_bytes()).is_err() {
            return;
        }
    }
}

#[tokio::test]
async fn command_output_past_the_cap_should_end_the_command_as_node_max_buffer_does() {
    let exe = std::env::current_exe().expect("the test binary");
    let result = run_command(CommandPlan {
        file: exe.to_string_lossy().into_owned(),
        args: [
            "work_items::real_ports::tests::print_three_mib_helper",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ]
        .map(str::to_owned)
        .to_vec(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        timeout_ms: 60_000,
    })
    .await;
    assert_ne!(result.code, 0, "a command past maxBuffer fails");
    assert_eq!(result.stderr, "stdout maxBuffer length exceeded");
    assert!(result.stdout.len() <= COMMAND_OUTPUT_MAX_BYTES);
}
