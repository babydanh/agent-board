//! P3 dispatch and stream guarantees (task 3.0b, TC-RPC-10..14): lossless
//! notifications, the generation in the hello, admission order without
//! per-call Busy, per-key ordered queues and what a closed peer aborts.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pa_rpc::{
    BoxFuture, Endpoint, Hub, Registry, Replica, RpcClient, RpcError, RpcServer, Secret,
    ServeOptions, Service,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Semaphore;

const CALL_TIMEOUT: Duration = Duration::from_secs(20);

/// Shared state of the test services.
#[derive(Default)]
struct State {
    admitted: AtomicUsize,
    flag: AtomicBool,
    /// Order in which ordered writes ran, as (key, n).
    order: Mutex<Vec<(String, u64)>>,
    /// Closed gate: a blocked write waits for a permit here.
    gate: OnceLock<Arc<Semaphore>>,
    held: tokio::sync::Mutex<()>,
    overflowed: Mutex<Vec<String>>,
}

impl State {
    fn gate(&self) -> Arc<Semaphore> {
        Arc::clone(self.gate.get_or_init(|| Arc::new(Semaphore::new(0))))
    }
}

struct Lab {
    hub: Hub,
    state: Arc<State>,
}

impl Service for Lab {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let hub = self.hub.clone();
        let state = Arc::clone(&self.state);
        match method {
            "count" => {
                state.admitted.fetch_add(1, Ordering::SeqCst);
                let ms = params["ms"].as_u64().unwrap_or(0);
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    Ok(Value::Null)
                })
            }
            "read" => {
                let seen = state.admitted.load(Ordering::SeqCst);
                Box::pin(async move { Ok(json!(seen)) })
            }
            "setFlag" => {
                state.flag.store(true, Ordering::SeqCst);
                Box::pin(async { Ok(Value::Null) })
            }
            "waitFlag" => Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Ok(json!(state.flag.load(Ordering::SeqCst)))
            }),
            "generation" => {
                let generation = hub.generation();
                Box::pin(async move { Ok(json!(generation)) })
            }
            "echo" => Box::pin(async move { Ok(params) }),
            "emit" => {
                let count = params["count"].as_u64().unwrap_or(0);
                for n in 0..count {
                    hub.notify("lab.tick", &json!({ "n": n }));
                }
                Box::pin(async move { Ok(json!(count)) })
            }
            "nested" => Box::pin(async move { hub.call("node.inner", params, CALL_TIMEOUT).await }),
            "hold" => Box::pin(async move {
                let _guard = state.held.lock().await;
                hub.call("node.slow", Value::Null, CALL_TIMEOUT).await
            }),
            "touch" => {
                // A synchronous part never blocks: it only tries the lock.
                let busy = state.held.try_lock().is_err();
                Box::pin(async move { Ok(json!(busy)) })
            }
            "spawn" => {
                let (survived, dropped) = signals(&params);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    let _ = survived.send("survived");
                });
                Box::pin(async move {
                    let _guard = DropSignal(dropped);
                    std::future::pending().await
                })
            }
            other => {
                let missing = RpcError::MethodNotFound(other.to_owned());
                Box::pin(async move { Err(missing) })
            }
        }
    }
}

type Signal = tokio::sync::mpsc::UnboundedSender<&'static str>;

static SIGNALS: OnceLock<Mutex<Option<(Signal, Signal)>>> = OnceLock::new();

fn signals(_params: &Value) -> (Signal, Signal) {
    SIGNALS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap()
        .clone()
        .expect("signals installed")
}

struct DropSignal(Signal);

impl Drop for DropSignal {
    fn drop(&mut self) {
        let _ = self.0.send("dropped");
    }
}

/// Ordered terminal-like service: writes per id run FIFO to completion.
struct Term {
    hub: Hub,
    state: Arc<State>,
}

impl Service for Term {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let state = Arc::clone(&self.state);
        let id = params["id"].as_str().unwrap_or_default().to_owned();
        if method == "dispose" {
            self.hub.drop_ordered("term", &id);
            return Box::pin(async { Ok(Value::Null) });
        }
        Box::pin(async move {
            let n = params["n"].as_u64().unwrap_or(0);
            if params["block"] == json!(true) {
                let _permit = state.gate().acquire_owned().await.unwrap();
            }
            assert!(
                params["panic"] != json!(true),
                "handler panicked on purpose"
            );
            for _ in 0..(n % 5) {
                tokio::task::yield_now().await;
            }
            state.order.lock().unwrap().push((id, n));
            Ok(json!(n))
        })
    }
}

fn term_key(method: &str, params: &Value) -> Option<String> {
    matches!(method, "write" | "resize")
        .then(|| params["id"].as_str().map(str::to_owned))
        .flatten()
}

struct Fixture {
    _server: RpcServer,
    endpoint: Endpoint,
    secret: Secret,
    hub: Hub,
    state: Arc<State>,
}

fn serve(options: ServeOptions) -> Fixture {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let state = Arc::new(State::default());
    let registry = Registry::new();
    let hub = registry.hub();
    let overflow_state = Arc::clone(&state);
    let registry = registry
        .with(
            "lab",
            Arc::new(Lab {
                hub: hub.clone(),
                state: Arc::clone(&state),
            }),
        )
        .with_ordered(
            "term",
            Arc::new(Term {
                hub: hub.clone(),
                state: Arc::clone(&state),
            }),
            term_key,
            Arc::new(move |key: &str| {
                overflow_state
                    .overflowed
                    .lock()
                    .unwrap()
                    .push(key.to_owned());
            }),
        );
    let server = RpcServer::serve_with(&endpoint, secret.clone(), registry, options).unwrap();
    Fixture {
        _server: server,
        endpoint,
        secret,
        hub,
        state,
    }
}

/// Raw NDJSON connection, so a test controls when frames are read.
struct Raw {
    reader: BufReader<tokio::io::ReadHalf<pa_rpc::RpcStream>>,
    writer: tokio::io::WriteHalf<pa_rpc::RpcStream>,
}

impl Raw {
    async fn hello(fixture: &Fixture, generation: Option<u64>) -> (Raw, Value) {
        let (read, writer) = tokio::io::split(fixture.endpoint.connect().await.unwrap());
        let mut raw = Raw {
            reader: BufReader::new(read),
            writer,
        };
        let mut params = json!({ "secret": fixture.secret.expose(), "nonce": "n" });
        if let Some(generation) = generation {
            params["generation"] = json!(generation);
        }
        raw.send(&json!({ "jsonrpc": "2.0", "id": 0, "method": "rpc.hello", "params": params }))
            .await;
        let reply = raw.recv().await.unwrap();
        (raw, reply)
    }

    /// Writes one frame; a closed connection is left for `recv` to report.
    async fn send(&mut self, frame: &Value) {
        let mut line = serde_json::to_vec(frame).unwrap();
        line.push(b'\n');
        let _ = self.writer.write_all(&line).await;
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
    }

    /// Next frame, or None at end of stream (or a broken pipe).
    async fn recv(&mut self) -> Option<Value> {
        let mut line = String::new();
        let read = tokio::time::timeout(CALL_TIMEOUT, self.reader.read_line(&mut line))
            .await
            .expect("no frame within the deadline")
            .ok()?;
        (read > 0).then(|| serde_json::from_str(&line).unwrap())
    }

    /// Replies for ids 1..=count, by id, skipping notifications.
    async fn replies(&mut self, count: usize) -> Vec<Value> {
        let mut out = vec![Value::Null; count];
        let mut seen = 0;
        while seen < count {
            let frame = self.recv().await.unwrap();
            if let Some(id) = frame["id"].as_u64() {
                out[usize::try_from(id).unwrap() - 1] = frame;
                seen += 1;
            }
        }
        out
    }
}

// TC-RPC-10 --------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_10_lossless_waits_for_space_and_is_never_dropped_while_droppable_overflow() {
    let fixture = serve(ServeOptions {
        queue_capacity: 4,
        lossless_budget_bytes: 8 * 1024,
        ..ServeOptions::default()
    });
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    let pad = "x".repeat(1024);
    let deadline = Duration::from_millis(300);
    let mut sent = 0_u64;
    let error = loop {
        for _ in 0..3 {
            fixture.hub.notify("lab.drop", &json!({}));
        }
        let frame = json!({ "i": sent, "pad": pad });
        match fixture
            .hub
            .notify_lossless("lab.keep", &frame, Some(deadline))
            .await
        {
            Ok(()) => sent += 1,
            Err(error) => break error,
        }
    };
    assert_eq!(error, RpcError::Timeout(deadline));
    let (mut next, mut resync) = (0_u64, false);
    while next < sent || !resync {
        let frame = raw.recv().await.unwrap();
        match frame["method"].as_str() {
            Some("lab.keep") => {
                assert_eq!(
                    frame["params"]["i"].as_u64(),
                    Some(next),
                    "lossless frame lost"
                );
                next += 1;
            }
            Some("rpc.resync") => resync = true,
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_10_the_close_frame_bypasses_a_full_budget_and_follows_earlier_lossless_frames() {
    let fixture = serve(ServeOptions {
        lossless_budget_bytes: 8 * 1024,
        ..ServeOptions::default()
    });
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    let pad = "x".repeat(1024);
    let deadline = Duration::from_millis(300);
    let mut sent = 0_u64;
    while fixture
        .hub
        .notify_lossless(
            "lab.keep",
            &json!({ "i": sent, "pad": pad }),
            Some(deadline),
        )
        .await
        .is_ok()
    {
        sent += 1;
    }
    let closed = fixture
        .hub
        .notify_lossless_close("lab.closed", &json!({ "after": sent }));
    let mut seen = Vec::new();
    loop {
        let frame = raw.recv().await.unwrap();
        match frame["method"].as_str() {
            Some("lab.keep") => seen.push(frame["params"]["i"].as_u64().unwrap()),
            Some("lab.closed") => break,
            _ => {}
        }
    }
    assert_eq!((closed, seen), (Ok(()), (0..sent).collect::<Vec<_>>()));
}

#[tokio::test]
async fn tc_rpc_10_lossless_without_a_peer_is_not_connected() {
    let fixture = serve(ServeOptions::default());
    let sent = fixture
        .hub
        .notify_lossless("lab.keep", &Value::Null, None)
        .await;
    assert_eq!(sent, Err(RpcError::NotConnected));
}

// TC-RPC-11 --------------------------------------------------------------

#[tokio::test]
async fn tc_rpc_11_hello_carries_the_generation() {
    let fixture = serve(ServeOptions::default());
    let (mut raw, _) = Raw::hello(&fixture, Some(7)).await;
    raw.request(1, "lab.generation", Value::Null).await;
    assert_eq!(raw.recv().await.unwrap()["result"], json!(7));
}

#[tokio::test]
async fn tc_rpc_11_hub_has_no_generation_without_a_peer() {
    let fixture = serve(ServeOptions::default());
    assert_eq!(fixture.hub.generation(), None);
}

#[tokio::test]
async fn tc_rpc_11_hello_reply_carries_the_close_wait() {
    let fixture = serve(ServeOptions {
        close_wait: Some(Duration::from_secs(15)),
        ..ServeOptions::default()
    });
    let (_raw, reply) = Raw::hello(&fixture, Some(1)).await;
    assert_eq!(reply["result"]["closeWaitMs"], json!(15_000));
}

#[tokio::test]
async fn tc_rpc_11_rust_client_offers_its_generation() {
    let fixture = serve(ServeOptions::default());
    let client = RpcClient::connect_as(
        &fixture.endpoint,
        fixture.secret.clone(),
        Registry::new(),
        3,
    )
    .await
    .unwrap();
    let generation = client
        .call("lab.generation", Value::Null, CALL_TIMEOUT)
        .await;
    assert_eq!(generation, Ok(json!(3)));
}

// TC-RPC-12 --------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_12_ten_thousand_writes_on_one_key_arrive_in_order() {
    let fixture = serve(ServeOptions::default());
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    for n in 0..10_000_u64 {
        raw.request(n + 1, "term.write", json!({ "id": "t1", "n": n }))
            .await;
    }
    let replies = raw.replies(10_000).await;
    assert!(replies.iter().all(|r| r.get("result").is_some()));
    let order: Vec<u64> = fixture
        .state
        .order
        .lock()
        .unwrap()
        .iter()
        .map(|(_, n)| *n)
        .collect();
    assert_eq!(order, (0..10_000).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_12_a_blocked_key_leaves_other_keys_and_services_running() {
    let fixture = serve(ServeOptions {
        max_in_flight: 2,
        ..ServeOptions::default()
    });
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    raw.request(1, "term.write", json!({ "id": "a", "n": 0, "block": true }))
        .await;
    raw.request(2, "term.write", json!({ "id": "a", "n": 1 }))
        .await;
    raw.request(3, "term.write", json!({ "id": "b", "n": 2 }))
        .await;
    raw.request(4, "lab.echo", json!("other")).await;
    // 3 and 4 answer while key "a" is still blocked.
    let mut early = Vec::new();
    while early.len() < 2 {
        let frame = raw.recv().await.unwrap();
        early.push(frame["id"].as_u64().unwrap());
    }
    early.sort_unstable();
    fixture.state.gate().add_permits(1);
    let mut late = Vec::new();
    while late.len() < 2 {
        let frame = raw.recv().await.unwrap();
        assert!(frame.get("result").is_some(), "{frame}");
        late.push(frame["id"].as_u64().unwrap());
    }
    assert_eq!((early, late), (vec![3, 4], vec![1, 2]));
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_12_overflowing_a_key_fails_its_queue_and_runs_on_overflow() {
    let fixture = serve(ServeOptions {
        ordered_key_cap_bytes: 1024,
        ..ServeOptions::default()
    });
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    let pad = "p".repeat(300);
    raw.request(1, "term.write", json!({ "id": "a", "n": 0, "block": true }))
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    for id in 2..=4 {
        raw.request(id, "term.write", json!({ "id": "a", "n": id, "pad": pad }))
            .await;
    }
    let mut failed = Vec::new();
    while failed.len() < 3 {
        let frame = raw.recv().await.unwrap();
        failed.push((
            frame["id"].as_u64().unwrap(),
            frame["error"]["data"]["key"].clone(),
        ));
    }
    failed.sort_by_key(|(id, _)| *id);
    fixture.state.gate().add_permits(1);
    let head = raw.recv().await.unwrap();
    assert_eq!(
        (
            failed,
            head["id"].clone(),
            fixture.state.overflowed.lock().unwrap().clone()
        ),
        (
            vec![(2, json!("a")), (3, json!("a")), (4, json!("a"))],
            json!(1),
            vec!["a".to_owned()]
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_12_a_panicking_ordered_handler_fails_its_queue_and_frees_its_key() {
    let fixture = serve(ServeOptions::default());
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    raw.request(
        1,
        "term.write",
        json!({ "id": "a", "n": 0, "block": true, "panic": true }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    raw.request(2, "term.write", json!({ "id": "a", "n": 1 }))
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    fixture.state.gate().add_permits(1);
    let failed = raw.replies(2).await;
    raw.request(3, "term.write", json!({ "id": "a", "n": 2 }))
        .await;
    let later = raw.recv().await.unwrap();
    assert_eq!(
        (
            failed[0]["error"]["data"]["class"].clone(),
            failed[1]["error"]["data"]["class"].clone(),
            later["result"].clone()
        ),
        (json!("RpcPanic"), json!("RpcPanic"), json!(2))
    );
}

#[test]
fn tc_rpc_12_overflow_is_typed_with_its_key() {
    let error = RpcError::Overflow {
        key: "t1".to_owned(),
    };
    assert_eq!(error.to_string(), "rpc ordered queue overflowed for t1");
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_12_drop_ordered_answers_one_keys_queue_null_and_leaves_others() {
    let fixture = serve(ServeOptions::default());
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    raw.request(1, "term.write", json!({ "id": "a", "n": 0, "block": true }))
        .await;
    // Let the head start: a head that has not started yet is queued too.
    tokio::time::sleep(Duration::from_millis(100)).await;
    raw.request(2, "term.write", json!({ "id": "a", "n": 1 }))
        .await;
    raw.request(3, "term.write", json!({ "id": "a", "n": 2 }))
        .await;
    raw.request(4, "term.dispose", json!({ "id": "a" })).await;
    raw.request(5, "term.write", json!({ "id": "b", "n": 3 }))
        .await;
    let mut early = Vec::new();
    while early.len() < 4 {
        let frame = raw.recv().await.unwrap();
        early.push((frame["id"].as_u64().unwrap(), frame["result"].clone()));
    }
    early.sort_by_key(|(id, _)| *id);
    fixture.state.gate().add_permits(1);
    raw.recv().await.unwrap();
    let ran: Vec<(String, u64)> = fixture.state.order.lock().unwrap().clone();
    assert_eq!(
        (early, ran),
        (
            vec![
                (2, Value::Null),
                (3, Value::Null),
                (4, Value::Null),
                (5, json!(3))
            ],
            vec![("b".to_owned(), 3), ("a".to_owned(), 0)]
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_12_lossless_flood_leaves_replicas_and_resync_flowing() {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let state = Arc::new(State::default());
    let registry = Registry::new();
    let hub = registry.hub();
    let replica = Replica::new(&hub, "roster", json!([]));
    let registry = registry.with(
        "lab",
        Arc::new(Lab {
            hub: hub.clone(),
            state,
        }),
    );
    let options = ServeOptions {
        queue_capacity: 8,
        lossless_budget_bytes: 4 * 1024,
        ..ServeOptions::default()
    };
    let _server = RpcServer::serve_with(&endpoint, secret.clone(), registry, options).unwrap();
    let mut client = RpcClient::connect(&endpoint, secret, Registry::new())
        .await
        .unwrap();
    let flood_hub = hub.clone();
    let flood = tokio::spawn(async move {
        let pad = "f".repeat(1024);
        while flood_hub
            .notify_lossless("lab.flood", &json!({ "pad": pad }), None)
            .await
            .is_ok()
        {}
    });
    client
        .call("lab.emit", json!({ "count": 50 }), CALL_TIMEOUT)
        .await
        .unwrap();
    replica.publish(json!(["p1"]));
    let (mut resync, mut published) = (false, false);
    while !(resync && published) {
        let note = tokio::time::timeout(CALL_TIMEOUT, client.next_notification())
            .await
            .unwrap()
            .unwrap();
        resync |= note.method == "rpc.resync";
        published |= note.method == "roster.$replica";
    }
    flood.abort();
}

// TC-RPC-13 --------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_13_a_later_sync_part_is_visible_to_an_earlier_waiting_future() {
    let fixture = serve(ServeOptions::default());
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    raw.request(1, "lab.waitFlag", Value::Null).await;
    raw.request(2, "lab.setFlag", Value::Null).await;
    let replies = raw.replies(2).await;
    assert_eq!(replies[0]["result"], json!(true));
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_13_a_thousand_parallel_calls_on_256_permits_all_run_without_busy() {
    let fixture = serve(ServeOptions::default());
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    for id in 1..=1_000 {
        raw.request(id, "lab.count", json!({ "ms": 100 })).await;
    }
    raw.request(1_001, "lab.read", Value::Null).await;
    let replies = raw.replies(1_001).await;
    let errors = replies.iter().filter(|r| r.get("error").is_some()).count();
    assert_eq!(
        (errors, replies[1_000]["result"].clone()),
        (0, json!(1_000))
    );
}

/// Node side of the nested chain: each reverse call makes a C call back.
struct Inner(Arc<OnceLock<Arc<RpcClient>>>);

impl Service for Inner {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let client = self.0.get().cloned();
        let method = method.to_owned();
        Box::pin(async move {
            match method.as_str() {
                "inner" => {
                    let client = client.ok_or(RpcError::NotConnected)?;
                    client.call("lab.echo", params, CALL_TIMEOUT).await
                }
                "slow" => {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    Ok(json!("slow"))
                }
                other => Err(RpcError::MethodNotFound(other.to_owned())),
            }
        })
    }
}

async fn node_pair(fixture: &Fixture) -> Arc<RpcClient> {
    let slot = Arc::new(OnceLock::new());
    let handlers = Registry::new().with("node", Arc::new(Inner(Arc::clone(&slot))));
    let client = Arc::new(
        RpcClient::connect(&fixture.endpoint, fixture.secret.clone(), handlers)
            .await
            .unwrap(),
    );
    let _ = slot.set(Arc::clone(&client));
    client
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_13_nested_calls_complete_while_every_permit_is_parked_in_a_reverse_call() {
    let fixture = serve(ServeOptions::default());
    let client = node_pair(&fixture).await;
    let calls: Vec<_> = (0..256)
        .map(|n| {
            let client = Arc::clone(&client);
            tokio::spawn(async move { client.call("lab.nested", json!(n), CALL_TIMEOUT).await })
        })
        .collect();
    let mut answers = Vec::new();
    for call in calls {
        answers.push(call.await.unwrap());
    }
    let expected: Vec<_> = (0..256).map(|n| Ok(json!(n))).collect();
    assert_eq!(answers, expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_13_a_sync_part_runs_while_a_task_of_its_service_awaits_a_reverse_reply() {
    let fixture = serve(ServeOptions::default());
    let client = node_pair(&fixture).await;
    let holder = Arc::clone(&client);
    let hold =
        tokio::spawn(async move { holder.call("lab.hold", Value::Null, CALL_TIMEOUT).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let touched = tokio::time::timeout(
        Duration::from_secs(2),
        client.call("lab.touch", Value::Null, CALL_TIMEOUT),
    )
    .await;
    assert_eq!(
        (touched, hold.await.unwrap()),
        (Ok(Ok(json!(true))), Ok(json!("slow")))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_13_pending_bytes_past_the_cap_close_the_connection() {
    let fixture = serve(ServeOptions {
        max_in_flight: 1,
        pending_bytes_cap: 4 * 1024,
        ..ServeOptions::default()
    });
    let (mut raw, _) = Raw::hello(&fixture, None).await;
    let pad = "q".repeat(500);
    raw.request(1, "lab.count", json!({ "ms": 10_000 })).await;
    for id in 2..40 {
        raw.request(id, "lab.count", json!({ "ms": 0, "pad": pad }))
            .await;
    }
    let mut busy = 0;
    while let Some(frame) = raw.recv().await {
        busy += usize::from(frame["error"]["data"]["class"] == json!("RpcBusy"));
    }
    assert_eq!(busy, 0, "a call was answered Busy instead of closing");
}

// TC-RPC-14 --------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_14_close_aborts_call_futures_but_not_tasks_a_service_spawned() {
    let (survived, mut seen_survived) = tokio::sync::mpsc::unbounded_channel();
    let (dropped, mut seen_dropped) = tokio::sync::mpsc::unbounded_channel();
    *SIGNALS.get_or_init(Mutex::default).lock().unwrap() = Some((survived, dropped));
    let fixture = serve(ServeOptions::default());
    let client = RpcClient::connect(&fixture.endpoint, fixture.secret.clone(), Registry::new())
        .await
        .unwrap();
    let caller = tokio::spawn(async move {
        let _ = client.call("lab.spawn", Value::Null, CALL_TIMEOUT).await;
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    caller.abort();
    let wait = Duration::from_secs(5);
    let dropped = tokio::time::timeout(wait, seen_dropped.recv()).await;
    let survived = tokio::time::timeout(wait, seen_survived.recv()).await;
    assert_eq!(
        (dropped, survived),
        (Ok(Some("dropped")), Ok(Some("survived")))
    );
}
