//! Host behaviour against a raw client speaking the extension's protocol.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use super::{BoxFuture, BridgeConfig, Delivery, OmpBridge, RpcHandler, RpcOutcome};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn endpoint() -> String {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let tag = format!("{}-{n}", std::process::id());
    if cfg!(windows) {
        format!(r"\\.\pipe\pa-os-omp-bridge-test-{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("pa-os-omp-bridge-{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// Answers every request with a fixed outcome after a delay.
struct Fixed(RpcOutcome, Duration);

impl RpcHandler for Fixed {
    fn call(&self, _request: String) -> BoxFuture<RpcOutcome> {
        let (outcome, delay) = (self.0.clone(), self.1);
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            outcome
        })
    }
}

fn config(endpoint: &str) -> BridgeConfig {
    BridgeConfig {
        session_id: "s1".to_owned(),
        run_epoch: 7,
        role: "worker".to_owned(),
        endpoint: endpoint.to_owned(),
        nonce: "n".repeat(64),
        rpc_timeout: Duration::from_millis(200),
        handshake_timeout: Duration::from_secs(5),
    }
}

type Client = (
    BufReader<tokio::io::ReadHalf<super::listener::BoxStream>>,
    tokio::io::WriteHalf<super::listener::BoxStream>,
);

#[cfg_attr(
    windows,
    expect(
        clippy::unused_async,
        reason = "the unix client connects asynchronously"
    )
)]
async fn connect(endpoint: &str) -> Client {
    #[cfg(windows)]
    let stream: super::listener::BoxStream = Box::new(
        tokio::net::windows::named_pipe::ClientOptions::new()
            .open(endpoint)
            .expect("pipe opens"),
    );
    #[cfg(unix)]
    let stream: super::listener::BoxStream = Box::new(
        tokio::net::UnixStream::connect(endpoint)
            .await
            .expect("socket connects"),
    );
    let (read, write) = tokio::io::split(stream);
    (BufReader::new(read), write)
}

async fn send(client: &mut Client, line: &str) {
    client
        .1
        .write_all(format!("{line}\n").as_bytes())
        .await
        .expect("write");
}

async fn next_line(client: &mut Client) -> String {
    let mut line = String::new();
    let read = tokio::time::timeout(Duration::from_secs(5), client.0.read_line(&mut line)).await;
    assert!(matches!(read, Ok(Ok(_))), "a line arrives");
    line
}

async fn next_delivery(rx: &mut mpsc::Receiver<Delivery>) -> Option<Delivery> {
    tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .ok()
        .flatten()
}

fn hello(nonce: &str, epoch: &str) -> String {
    format!(r#"{{"v":1,"t":"hello","sessionId":"s1","runEpoch":{epoch},"nonce":"{nonce}"}}"#)
}

fn bound(handler: Fixed) -> (OmpBridge, mpsc::Receiver<Delivery>, String) {
    let endpoint = endpoint();
    let (tx, rx) = mpsc::channel(16);
    let bridge = OmpBridge::bind(config(&endpoint), Arc::new(handler), tx).expect("binds");
    (bridge, rx, endpoint)
}

fn quiet() -> Fixed {
    Fixed(RpcOutcome::Answered("null".to_owned()), Duration::ZERO)
}

#[tokio::test]
async fn an_authenticated_hello_is_acked_in_node_bytes_and_reports_ready() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7.0")).await;
    assert_eq!(
        next_line(&mut client).await,
        "{\"v\":1,\"t\":\"ack\",\"sessionId\":\"s1\",\"runEpoch\":7}\n"
    );
    assert_eq!(next_delivery(&mut rx).await, Some(Delivery::Ready));
    bridge.dispose();
}

#[tokio::test]
async fn a_wrong_nonce_is_refused_and_the_channel_dropped() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello("wrong", "7")).await;
    let codes = [next_delivery(&mut rx).await, next_delivery(&mut rx).await];
    let codes: Vec<bool> = codes
        .iter()
        .zip(["omp_bridge_bad_handshake", "omp_bridge_disconnected"])
        .map(|(item, code)| matches!(item, Some(Delivery::Event(text)) if text.contains(code)))
        .collect();
    assert_eq!(codes, vec![true, true]);
    bridge.dispose();
}

#[tokio::test]
async fn an_unanswered_call_is_answered_with_the_timeout_code() {
    let (bridge, mut rx, endpoint) = bound(Fixed(RpcOutcome::Failed, Duration::from_secs(5)));
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7")).await;
    next_line(&mut client).await;
    next_delivery(&mut rx).await;
    let rpc = r#"{"v":1,"t":"rpc","id":"r1","method":"authorize_tool","params":{"sessionId":"s1","runEpoch":7,"toolCallId":"c","toolName":"read","input":{"b":1,"a":2}}}"#;
    send(&mut client, rpc).await;
    let answer = next_line(&mut client).await;
    assert_eq!(
        answer,
        "{\"v\":1,\"t\":\"rpc_result\",\"id\":\"r1\",\"ok\":false,\"error\":{\"code\":\"omp_bridge_rpc_timeout\",\"message\":\"the host did not answer a correlated call in time\"}}\n"
    );
    bridge.dispose();
}

#[tokio::test]
async fn an_event_reaches_the_owner_exactly_as_the_extension_wrote_it() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7")).await;
    next_line(&mut client).await;
    next_delivery(&mut rx).await;
    send(
        &mut client,
        r#"{"v":1,"t":"event","event":{"k":"text","z":1.0,"a":"x"}}"#,
    )
    .await;
    let event = next_delivery(&mut rx).await;
    assert_eq!(
        event,
        Some(Delivery::Event(
            r#"{"k":"text","z":1.0,"a":"x"}"#.to_owned()
        ))
    );
    bridge.dispose();
}

#[tokio::test]
async fn a_second_client_is_refused_while_the_first_holds_the_channel() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let _first = connect(&endpoint).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let _second = connect(&endpoint).await;
    let refused = next_delivery(&mut rx).await;
    assert!(
        matches!(refused, Some(Delivery::Event(text)) if text.contains("omp_bridge_duplicate_client"))
    );
    bridge.dispose();
}

#[tokio::test]
async fn dispose_answers_calls_in_flight_and_closes_the_owner_channel() {
    let (bridge, mut rx, endpoint) = bound(Fixed(RpcOutcome::Failed, Duration::from_secs(5)));
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7")).await;
    next_line(&mut client).await;
    next_delivery(&mut rx).await;
    let rpc = r#"{"v":1,"t":"rpc","id":"r9","method":"authorize_subagent","params":{"sessionId":"s1","runEpoch":7,"agent":"a","invocationKind":"task","patterns":[]}}"#;
    send(&mut client, rpc).await;
    while bridge.pending_rpcs() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    bridge.dispose();
    assert!(
        next_line(&mut client)
            .await
            .contains("\"id\":\"r9\",\"ok\":false,\"error\":{\"code\":\"omp_bridge_disconnected\"")
    );
    assert_eq!(next_delivery(&mut rx).await, None);
}
