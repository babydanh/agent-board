//! The ompBridge slice over a real RPC connection: a raw extension on the bridge pipe, Node's
//! side as the RPC peer (deliveries as notifications, host decisions as reverse calls).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use pa_rpc::{BoxFuture, Endpoint, Registry, RpcClient, RpcError, RpcServer, Secret, Service};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::OmpBridges;

const CALL: Duration = Duration::from_secs(20);
const GENERATION: u64 = 3;
const NONCE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Node's `ompBridge.rpc` handler: answers with whatever the test chose.
struct NodeRpc(Value);

impl Service for NodeRpc {
    fn call(&self, _method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let mut answer = self.0.clone();
        if answer == json!("echo") {
            answer = json!({ "ok": true, "result": params["request"] });
        }
        Box::pin(async move {
            if answer.is_null() {
                return Err(RpcError::service("Error", None, "boom".to_owned()));
            }
            Ok(answer)
        })
    }
}

struct Harness {
    _server: RpcServer,
    client: RpcClient,
    service: Arc<OmpBridges>,
}

async fn harness(answer: Value) -> Harness {
    let registry = Registry::new();
    let service = Arc::new(OmpBridges::new(registry.hub()));
    let registry = registry.with(super::NAME, service.clone());
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let handlers = Registry::new().with(super::NAME, Arc::new(NodeRpc(answer)));
    let client = RpcClient::connect_as(&endpoint, secret, handlers, GENERATION)
        .await
        .unwrap();
    Harness {
        _server: server,
        client,
        service,
    }
}

fn bridge_endpoint() -> String {
    let tag = format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    if cfg!(windows) {
        format!(r"\\.\pipe\pa-services-omp-bridge-{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("pa-svc-omp-{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

type Ext = (
    BufReader<tokio::io::ReadHalf<Box<dyn Pipe>>>,
    tokio::io::WriteHalf<Box<dyn Pipe>>,
);
trait Pipe: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Pipe for T {}

impl Harness {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.client
            .call(&format!("ompBridge.{method}"), params, CALL)
            .await
    }

    async fn open(&self, id: &str, endpoint: &str) {
        let params = json!({ "id": id, "endpoint": endpoint, "nonce": NONCE, "sessionId": "s1",
                             "runEpoch": 2, "role": "worker", "rpcTimeoutMs": 300 });
        self.call("open", params).await.unwrap();
    }

    async fn notification(&mut self) -> (String, Value) {
        let next = tokio::time::timeout(CALL, self.client.next_notification()).await;
        let note = next.unwrap().unwrap();
        (note.method, note.params)
    }

    /// The next notification other than the droppable pending count.
    async fn delivery(&mut self) -> (String, Value) {
        loop {
            let note = self.notification().await;
            if note.0 != "ompBridge.pending" {
                return note;
            }
        }
    }
}

async fn extension(endpoint: &str) -> Ext {
    #[cfg(windows)]
    let pipe: Box<dyn Pipe> = Box::new(
        tokio::net::windows::named_pipe::ClientOptions::new()
            .open(endpoint)
            .unwrap(),
    );
    #[cfg(unix)]
    let pipe: Box<dyn Pipe> = Box::new(tokio::net::UnixStream::connect(endpoint).await.unwrap());
    let (read, write) = tokio::io::split(pipe);
    let mut ext = (BufReader::new(read), write);
    let hello = format!(r#"{{"v":1,"t":"hello","sessionId":"s1","runEpoch":2,"nonce":"{NONCE}"}}"#);
    send(&mut ext, &hello).await;
    line(&mut ext).await;
    ext
}

async fn send(ext: &mut Ext, line: &str) {
    ext.1
        .write_all(format!("{line}\n").as_bytes())
        .await
        .unwrap();
}

async fn line(ext: &mut Ext) -> String {
    let mut text = String::new();
    tokio::time::timeout(CALL, ext.0.read_line(&mut text))
        .await
        .unwrap()
        .unwrap();
    text
}

fn company_code(error: &RpcError) -> Option<&str> {
    match error {
        RpcError::Service { class, code, .. } if class == "CompanyError" => code.as_deref(),
        _ => None,
    }
}

#[tokio::test]
async fn deliveries_reach_node_numbered_and_unchanged() {
    let mut h = harness(json!("echo")).await;
    let endpoint = bridge_endpoint();
    h.open("b1", &endpoint).await;
    let mut ext = extension(&endpoint).await;
    assert_eq!(
        h.delivery().await,
        ("ompBridge.ready".to_owned(), json!({ "id": "b1", "n": 1 }))
    );
    send(
        &mut ext,
        r#"{"v":1,"t":"event","event":{"k":"text","z":1.0}}"#,
    )
    .await;
    let event = json!({ "id": "b1", "n": 2, "event": r#"{"k":"text","z":1.0}"# });
    assert_eq!(h.delivery().await, ("ompBridge.event".to_owned(), event));
    h.call("dispose", json!({ "id": "b1" })).await.unwrap();
    assert_eq!(
        h.delivery().await,
        ("ompBridge.closed".to_owned(), json!({ "id": "b1", "n": 2 }))
    );
}

#[tokio::test]
async fn an_extension_call_reaches_node_and_its_answer_comes_back_unchanged() {
    let mut h = harness(json!("echo")).await;
    let endpoint = bridge_endpoint();
    h.open("b2", &endpoint).await;
    let mut ext = extension(&endpoint).await;
    h.delivery().await;
    let rpc = r#"{"v":1,"t":"rpc","id":"r1","method":"authorize_tool","params":{"sessionId":"s1","runEpoch":2,"toolCallId":"c","toolName":"read","input":{"b":1}}}"#;
    send(&mut ext, rpc).await;
    let request = r#"{"sessionId":"s1","runEpoch":2,"id":"r1","method":"authorize_tool","toolCallId":"c","toolName":"read","input":{"b":1}}"#;
    let expected = format!(r#"{{"v":1,"t":"rpc_result","id":"r1","ok":true,"result":{request}}}"#);
    assert_eq!(line(&mut ext).await, format!("{expected}\n"));
}

#[tokio::test]
async fn a_node_handler_that_throws_is_answered_with_the_generic_failure() {
    let mut h = harness(Value::Null).await;
    let endpoint = bridge_endpoint();
    h.open("b3", &endpoint).await;
    let mut ext = extension(&endpoint).await;
    h.delivery().await;
    let rpc = r#"{"v":1,"t":"rpc","id":"r2","method":"authorize_subagent","params":{"sessionId":"s1","runEpoch":2,"agent":"a","invocationKind":"eval","patterns":[]}}"#;
    send(&mut ext, rpc).await;
    assert!(
        line(&mut ext)
            .await
            .contains(r#""code":"omp_bridge_rpc_failed""#)
    );
}

#[tokio::test]
async fn a_typed_refusal_from_node_passes_through() {
    let refusal = json!({ "ok": false, "code": "company_denied", "message": "no" });
    let mut h = harness(refusal).await;
    let endpoint = bridge_endpoint();
    h.open("b4", &endpoint).await;
    let mut ext = extension(&endpoint).await;
    h.delivery().await;
    let rpc = r#"{"v":1,"t":"rpc","id":"r3","method":"cancel_question","params":{"sessionId":"s1","runEpoch":2,"toolCallId":"c","questionId":"q","code":"x"}}"#;
    send(&mut ext, rpc).await;
    assert!(
        line(&mut ext)
            .await
            .contains(r#""error":{"code":"company_denied","message":"no"}"#)
    );
}

#[tokio::test]
async fn a_call_for_a_bridge_that_does_not_exist_is_refused_as_disconnected() {
    let h = harness(json!("echo")).await;
    let error = h
        .call("abort", json!({ "id": "nobody" }))
        .await
        .unwrap_err();
    assert_eq!(company_code(&error), Some("omp_bridge_disconnected"));
}

#[tokio::test]
async fn a_closed_generation_disposes_its_bridges_and_refuses_late_opens() {
    let h = harness(json!("echo")).await;
    let endpoint = bridge_endpoint();
    h.open("b5", &endpoint).await;
    h.service.close_generation(GENERATION).await;
    assert_eq!(super::lock(&h.service.state).bridges.len(), 0);
    let late = json!({ "id": "b6", "endpoint": bridge_endpoint(), "nonce": NONCE,
                       "sessionId": "s1", "runEpoch": 2, "role": "worker" });
    let error = h.call("open", late).await.unwrap_err();
    assert!(matches!(error, RpcError::NotConnected), "{error:?}");
    assert_eq!(super::lock(&h.service.state).bridges.len(), 0);
}

#[tokio::test]
async fn a_taken_endpoint_is_refused_with_the_node_code() {
    let h = harness(json!("echo")).await;
    let endpoint = bridge_endpoint();
    h.open("b7", &endpoint).await;
    let twin = json!({ "id": "b8", "endpoint": endpoint, "nonce": NONCE,
                       "sessionId": "s1", "runEpoch": 2, "role": "worker" });
    let error = h.call("open", twin).await.unwrap_err();
    assert_eq!(company_code(&error), Some("omp_bridge_disconnected"));
}

/// Opens a bridge whose extension never comes: it times out, reports and closes.
async fn open_timing_out(h: &mut Harness, id: &str) {
    let params = json!({ "id": id, "endpoint": bridge_endpoint(), "nonce": NONCE,
                         "sessionId": "s1", "runEpoch": 2, "role": "worker",
                         "handshakeTimeoutMs": 50 });
    h.call("open", params).await.unwrap();
    assert_eq!(h.delivery().await.0, "ompBridge.event");
    assert_eq!(
        h.delivery().await,
        ("ompBridge.closed".to_owned(), json!({ "id": id, "n": 1 }))
    );
}

#[tokio::test]
async fn status_of_a_bridge_that_closed_names_its_last_number() {
    let mut h = harness(json!("echo")).await;
    open_timing_out(&mut h, "b9").await;
    let status = h.call("status", json!({ "id": "b9" })).await;
    assert_eq!(status, Ok(json!({ "pending": 0, "n": 1, "closed": true })));
}

#[tokio::test]
async fn status_of_a_live_bridge_counts_what_was_sent() {
    let mut h = harness(json!("echo")).await;
    let endpoint = bridge_endpoint();
    h.open("b10", &endpoint).await;
    let _ext = extension(&endpoint).await;
    h.delivery().await;
    let status = h.call("status", json!({ "id": "b10" })).await;
    assert_eq!(status, Ok(json!({ "pending": 0, "n": 1, "closed": false })));
}

#[tokio::test]
async fn status_of_an_unknown_bridge_knows_nothing() {
    let h = harness(json!("echo")).await;
    let status = h.call("status", json!({ "id": "nobody" })).await;
    assert_eq!(status, Ok(json!({ "pending": 0, "n": 0, "closed": false })));
}

#[tokio::test]
async fn a_closed_bridge_record_ends_with_its_generation() {
    let mut h = harness(json!("echo")).await;
    open_timing_out(&mut h, "b11").await;
    h.service.close_generation(GENERATION).await;
    let state = super::lock(&h.service.state);
    assert_eq!((state.bridges.len(), state.ended.len()), (0, 0));
}

#[test]
fn ended_records_are_bounded_and_the_oldest_goes_first() {
    let mut state = super::State::default();
    for i in 0..=super::MAX_ENDED {
        let key = (1, i.to_string());
        state.bridges.insert(key.clone(), super::Entry::default());
        state.end(&key);
    }
    let first = (1, "0".to_owned());
    assert_eq!(
        (state.bridges.contains_key(&first), state.bridges.len()),
        (false, super::MAX_ENDED)
    );
}
