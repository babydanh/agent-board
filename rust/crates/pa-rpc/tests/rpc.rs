//! Integration tests for the host-to-Node RPC (task 1.1, TC-RPC-01..07).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use pa_rpc::{
    BoxFuture, Endpoint, Hub, Registry, Replica, RpcClient, RpcError, RpcServer, Secret,
    ServeOptions, Service,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// Test service: echo, slow calls, notification bursts and a roster-like start.
struct Probe {
    hub: Hub,
}

impl Service for Probe {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let hub = self.hub.clone();
        let method = method.to_owned();
        Box::pin(async move {
            match method.as_str() {
                "echo" => Ok(params),
                "wait" => {
                    let ms = params["ms"].as_u64().unwrap_or(0);
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    Ok(Value::Null)
                }
                "emit" => {
                    let count = params["count"].as_u64().unwrap_or(0);
                    for n in 0..count {
                        hub.notify("probe.tick", &json!({ "n": n }));
                    }
                    Ok(json!({ "sent": count }))
                }
                "start" => {
                    let pane = params["pane"].clone();
                    hub.notify("probe.roster", &json!({ "pane": pane }));
                    Ok(json!({ "pane": pane }))
                }
                "fail" => Err(RpcError::service(
                    "HerdrError",
                    Some("not_found"),
                    "no such pane",
                )),
                other => Err(RpcError::MethodNotFound(other.to_owned())),
            }
        })
    }
}

fn start(options: ServeOptions) -> (RpcServer, Endpoint, Secret) {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let registry = Registry::new();
    let hub = registry.hub();
    let registry = registry.with("probe", Arc::new(Probe { hub }));
    let server = RpcServer::serve_with(&endpoint, secret.clone(), registry, options).unwrap();
    (server, endpoint, secret)
}

async fn connect(endpoint: &Endpoint, secret: &Secret) -> RpcClient {
    RpcClient::connect(endpoint, secret.clone(), Registry::new())
        .await
        .unwrap()
}

#[tokio::test]
async fn call_returns_the_service_result() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let client = connect(&endpoint, &secret).await;
    let reply = client
        .call("probe.echo", json!({ "a": 1 }), CALL_TIMEOUT)
        .await
        .unwrap();
    assert_eq!(reply, json!({ "a": 1 }));
}

#[tokio::test]
async fn service_error_arrives_typed_with_class_and_code() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let client = connect(&endpoint, &secret).await;
    let error = client
        .call("probe.fail", Value::Null, CALL_TIMEOUT)
        .await
        .unwrap_err();
    assert_eq!(
        error,
        RpcError::service("HerdrError", Some("not_found"), "no such pane")
    );
}

#[tokio::test]
async fn unknown_service_is_method_not_found() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let client = connect(&endpoint, &secret).await;
    let error = client
        .call("nobody.here", Value::Null, CALL_TIMEOUT)
        .await
        .unwrap_err();
    assert!(matches!(error, RpcError::MethodNotFound(_)), "{error:?}");
}

#[tokio::test]
async fn tc_rpc_01_wrong_secret_is_refused() {
    let (_server, endpoint, _secret) = start(ServeOptions::default());
    let wrong = Secret::generate().unwrap();
    let error = RpcClient::connect(&endpoint, wrong, Registry::new())
        .await
        .unwrap_err();
    assert_eq!(error, RpcError::Unauthorized);
}

#[tokio::test]
async fn tc_rpc_02_deadline_gives_a_typed_timeout() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let client = connect(&endpoint, &secret).await;
    let started = Instant::now();
    let error = client
        .call(
            "probe.wait",
            json!({ "ms": 5_000 }),
            Duration::from_millis(100),
        )
        .await
        .unwrap_err();
    assert_eq!(error, RpcError::Timeout(Duration::from_millis(100)));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn tc_rpc_03_ten_thousand_notifications_arrive_in_order() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let mut client = connect(&endpoint, &secret).await;
    client
        .call("probe.emit", json!({ "count": 10_000 }), CALL_TIMEOUT)
        .await
        .unwrap();
    for expected in 0..10_000_u64 {
        let note = client.next_notification().await.unwrap();
        assert_eq!(
            (note.method.as_str(), note.params["n"].as_u64()),
            ("probe.tick", Some(expected))
        );
    }
}

#[tokio::test]
async fn tc_rpc_04_peer_killed_mid_call_gives_a_typed_error() {
    let (server, endpoint, secret) = start(ServeOptions::default());
    let client = connect(&endpoint, &secret).await;
    let killer = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        server.shutdown();
    });
    let started = Instant::now();
    let error = client
        .call(
            "probe.wait",
            json!({ "ms": 30_000 }),
            Duration::from_secs(30),
        )
        .await
        .unwrap_err();
    killer.await.unwrap();
    assert_eq!(error, RpcError::Disconnected);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn tc_rpc_04_reverse_call_to_a_vanished_client_gives_a_typed_error() {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let registry = Registry::new();
    let hub = registry.hub();
    let _server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let client = connect(&endpoint, &secret).await;
    drop(client);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let error = hub
        .call("node.workspaceFor", Value::Null, Duration::from_secs(5))
        .await
        .unwrap_err();
    assert!(
        matches!(error, RpcError::Disconnected | RpcError::NotConnected),
        "{error:?}"
    );
}

/// Node-side callback used by the reverse-call test.
struct Folders;

impl Service for Folders {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let answer = match method {
            "workspaceFor" => Ok(json!({ "folder": params["path"] })),
            other => Err(RpcError::MethodNotFound(other.to_owned())),
        };
        Box::pin(async move { answer })
    }
}

#[tokio::test]
async fn reverse_call_reaches_the_client_handler() {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let registry = Registry::new();
    let hub = registry.hub();
    let _server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let _client = RpcClient::connect(
        &endpoint,
        secret,
        Registry::new().with("node", Arc::new(Folders)),
    )
    .await
    .unwrap();
    let reply = hub
        .call("node.workspaceFor", json!({ "path": "C:/w" }), CALL_TIMEOUT)
        .await
        .unwrap();
    assert_eq!(reply, json!({ "folder": "C:/w" }));
}

/// Node-side callbacks that misbehave: one never answers, one throws.
struct Unreliable;

impl Service for Unreliable {
    fn call(&self, method: &str, _params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let method = method.to_owned();
        Box::pin(async move {
            match method.as_str() {
                "hang" => std::future::pending().await,
                "throw" => Err(RpcError::service(
                    "CompanyError",
                    Some("usage_unavailable"),
                    "usage is not available",
                )),
                other => Err(RpcError::MethodNotFound(other.to_owned())),
            }
        })
    }
}

/// A server with no services and a client serving `node.*` with [`Unreliable`].
async fn reverse_pair() -> (RpcServer, RpcClient, Hub) {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let registry = Registry::new();
    let hub = registry.hub();
    let server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let client = RpcClient::connect(
        &endpoint,
        secret,
        Registry::new().with("node", Arc::new(Unreliable)),
    )
    .await
    .unwrap();
    (server, client, hub)
}

#[tokio::test]
async fn tc_rpc_08_reverse_call_past_its_deadline_is_a_typed_timeout() {
    let (_server, _client, hub) = reverse_pair().await;
    let started = Instant::now();
    let error = hub
        .call("node.hang", Value::Null, Duration::from_millis(100))
        .await
        .unwrap_err();
    assert_eq!(
        (error, started.elapsed() < Duration::from_secs(2)),
        (RpcError::Timeout(Duration::from_millis(100)), true)
    );
}

#[tokio::test]
async fn tc_rpc_08_throwing_reverse_handler_gives_a_typed_error() {
    let (_server, _client, hub) = reverse_pair().await;
    let error = hub
        .call("node.throw", Value::Null, CALL_TIMEOUT)
        .await
        .unwrap_err();
    assert_eq!(
        error,
        RpcError::service(
            "CompanyError",
            Some("usage_unavailable"),
            "usage is not available"
        )
    );
}

/// A replica service: `roster.$replica` and `roster.add` (publishes the new state).
struct Roster {
    replica: Replica,
    panes: std::sync::Mutex<Vec<Value>>,
}

impl Service for Roster {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let result = match method {
            "$replica" => Ok(self.replica.snapshot()),
            "add" => {
                let mut panes = self.panes.lock().unwrap();
                panes.push(params);
                self.replica.publish(json!({ "snapshot": *panes }));
                Ok(Value::Null)
            }
            other => Err(RpcError::MethodNotFound(other.to_owned())),
        };
        Box::pin(async move { result })
    }
}

#[tokio::test]
async fn replica_versions_increase_and_the_snapshot_carries_the_latest() {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let registry = Registry::new();
    let replica = Replica::new(&registry.hub(), "roster", json!({ "snapshot": [] }));
    let roster = Roster {
        replica,
        panes: std::sync::Mutex::default(),
    };
    let registry = registry.with("roster", Arc::new(roster));
    let _server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let mut client = connect(&endpoint, &secret).await;

    let before = client
        .call("roster.$replica", Value::Null, CALL_TIMEOUT)
        .await
        .unwrap();
    client
        .call("roster.add", json!("p1"), CALL_TIMEOUT)
        .await
        .unwrap();
    let note = client.next_notification().await.unwrap();
    let after = client
        .call("roster.$replica", Value::Null, CALL_TIMEOUT)
        .await
        .unwrap();
    assert_eq!(
        (before, note.method.as_str(), note.params, after),
        (
            json!({ "version": 0, "state": { "snapshot": [] } }),
            "roster.$replica",
            json!({ "version": 1, "state": { "snapshot": ["p1"] } }),
            json!({ "version": 1, "state": { "snapshot": ["p1"] } }),
        )
    );
}

#[tokio::test]
async fn tc_rpc_05_reply_never_overtakes_an_earlier_notification() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let mut client = connect(&endpoint, &secret).await;
    for pane in 0..200 {
        client
            .call("probe.start", json!({ "pane": pane }), CALL_TIMEOUT)
            .await
            .unwrap();
        let note = client
            .try_next_notification()
            .expect("roster notification before the reply");
        assert_eq!(note.params["pane"], json!(pane));
    }
}

/// Raw NDJSON connection, so the test controls when frames are read.
struct Raw {
    reader: BufReader<tokio::io::ReadHalf<pa_rpc::RpcStream>>,
    writer: tokio::io::WriteHalf<pa_rpc::RpcStream>,
}

impl Raw {
    async fn open(endpoint: &Endpoint) -> Raw {
        let (read, writer) = tokio::io::split(endpoint.connect().await.unwrap());
        Raw {
            reader: BufReader::new(read),
            writer,
        }
    }

    async fn send(&mut self, frame: &Value) {
        let mut line = serde_json::to_vec(frame).unwrap();
        line.push(b'\n');
        self.writer.write_all(&line).await.unwrap();
    }

    /// Next frame, or None at end of stream.
    async fn recv(&mut self) -> Option<Value> {
        let mut line = String::new();
        let read = tokio::time::timeout(CALL_TIMEOUT, self.reader.read_line(&mut line))
            .await
            .unwrap()
            .ok()?;
        (read > 0).then(|| serde_json::from_str(&line).unwrap())
    }
}

#[tokio::test]
async fn tc_rpc_06_queue_overflow_sends_resync_then_flows_again() {
    let (_server, endpoint, secret) = start(ServeOptions {
        queue_capacity: 8,
        ..ServeOptions::default()
    });
    let mut raw = Raw::open(&endpoint).await;
    raw.send(&json!({ "jsonrpc": "2.0", "id": 0, "method": "rpc.hello", "params": { "secret": secret.expose(), "nonce": "n" } })).await;
    assert!(raw.recv().await.unwrap().get("result").is_some());
    raw.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "probe.emit", "params": { "count": 50_000 } })).await;

    let (mut ticks, mut resync, mut replied) = (0, false, false);
    while !(resync && replied) {
        let frame = raw.recv().await.unwrap();
        match frame["method"].as_str() {
            Some("probe.tick") => ticks += 1,
            Some("rpc.resync") => resync = true,
            _ => replied |= frame["id"] == json!(1),
        }
    }
    assert!(ticks < 50_000, "overflow dropped nothing: {ticks}");

    raw.send(
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "probe.emit", "params": { "count": 3 } }),
    )
    .await;
    let mut after = Vec::new();
    while after.len() < 4 {
        after.push(raw.recv().await.unwrap());
    }
    let methods: Vec<_> = after
        .iter()
        .map(|f| f["method"].as_str().unwrap_or("reply"))
        .collect();
    assert_eq!(methods, ["probe.tick", "probe.tick", "probe.tick", "reply"]);
}

#[tokio::test]
async fn tc_rpc_07_first_frame_without_the_secret_is_refused_and_closed() {
    let (_server, endpoint, _secret) = start(ServeOptions::default());
    let mut raw = Raw::open(&endpoint).await;
    raw.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "probe.echo", "params": {} }))
        .await;
    let reply = raw.recv().await.unwrap();
    assert_eq!(reply["error"]["code"], json!(-32002));
    assert!(
        raw.recv().await.is_none(),
        "connection stays open after a refused handshake"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn tc_rpc_07_second_creator_cannot_take_the_pipe_name() {
    let (_server, endpoint, _secret) = start(ServeOptions::default());
    let second = tokio::net::windows::named_pipe::ServerOptions::new()
        .first_pipe_instance(true)
        .create(endpoint.as_str());
    assert!(second.is_err(), "a second first-instance pipe was created");
}

#[cfg(unix)]
#[tokio::test]
async fn tc_rpc_07_socket_is_owner_only_and_cannot_be_rebound() {
    use std::os::unix::fs::PermissionsExt;
    let (_server, endpoint, _secret) = start(ServeOptions::default());
    let path = std::path::Path::new(endpoint.as_str());
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(path), mode(path.parent().unwrap())), (0o600, 0o700));
    assert!(
        tokio::net::UnixListener::bind(path).is_err(),
        "a second listener bound the socket"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn a_client_that_left_before_accept_does_not_wedge_the_pipe() {
    use tokio::net::windows::named_pipe::ClientOptions;
    let (_server, endpoint, secret) = start(ServeOptions::default());
    // The accept task has not run yet (current-thread runtime, no await so far),
    // so its first connect() finds a client that already left (ERROR_NO_DATA).
    drop(ClientOptions::new().open(endpoint.as_str()).unwrap());
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(5)).await;
        drop(ClientOptions::new().open(endpoint.as_str()));
    }
    let client = RpcClient::connect(&endpoint, secret, Registry::new()).await;
    let reply = client
        .unwrap()
        .call("probe.echo", json!(1), CALL_TIMEOUT)
        .await;
    assert_eq!(reply, Ok(json!(1)));
}

#[tokio::test]
async fn a_second_client_is_refused_while_the_first_is_connected() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let _first = connect(&endpoint, &secret).await;
    let second = RpcClient::connect(&endpoint, secret.clone(), Registry::new()).await;
    assert_eq!(second.unwrap_err(), RpcError::Busy);
}

#[tokio::test]
async fn a_new_client_is_admitted_once_the_first_left() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    drop(connect(&endpoint, &secret).await);
    let deadline = Instant::now() + Duration::from_secs(5);
    let client = loop {
        match RpcClient::connect(&endpoint, secret.clone(), Registry::new()).await {
            Ok(client) => break client,
            Err(error) => assert!(Instant::now() < deadline, "still refused: {error:?}"),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let reply = client.call("probe.echo", json!(2), CALL_TIMEOUT).await;
    assert_eq!(reply, Ok(json!(2)));
}

#[test]
fn secret_debug_output_never_shows_the_value() {
    let secret = Secret::generate().unwrap();
    assert!(!format!("{secret:?}").contains(secret.expose()));
}

/// Reports when a call starts and when its future is dropped.
struct DropSignal(tokio::sync::mpsc::UnboundedSender<&'static str>);

impl Drop for DropSignal {
    fn drop(&mut self) {
        let _ = self.0.send("dropped");
    }
}

/// A call that never ends on its own.
struct Stuck {
    events: tokio::sync::mpsc::UnboundedSender<&'static str>,
}

impl Service for Stuck {
    fn call(&self, _method: &str, _params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let events = self.events.clone();
        Box::pin(async move {
            let _guard = DropSignal(events.clone());
            let _ = events.send("started");
            std::future::pending().await
        })
    }
}

#[tokio::test]
async fn tc_rpc_09_dropped_connection_drops_the_calls_in_flight() {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let (events, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let registry = Registry::new().with("stuck", Arc::new(Stuck { events }));
    let _server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let client = connect(&endpoint, &secret).await;
    let caller = tokio::spawn(async move {
        let _ = client
            .call("stuck.forever", Value::Null, CALL_TIMEOUT)
            .await;
    });
    assert_eq!(seen.recv().await, Some("started"));
    // Aborting the caller drops the client, which closes the connection.
    caller.abort();
    let dropped = tokio::time::timeout(Duration::from_secs(5), seen.recv()).await;
    assert_eq!(dropped, Ok(Some("dropped")));
}

/// The notification stream can move to its own task while the client is shared
/// for calls (the `--engine rust` front door reads it in-process, task 3.10 b).
#[tokio::test]
async fn taken_notifications_arrive_while_the_client_is_shared_for_calls() {
    let (_server, endpoint, secret) = start(ServeOptions::default());
    let mut client = connect(&endpoint, &secret).await;
    let mut notes = client.take_notifications();
    let client = Arc::new(client);
    let caller = Arc::clone(&client);
    let reply = tokio::spawn(async move {
        caller
            .call("probe.start", json!({ "pane": "w1:p1" }), CALL_TIMEOUT)
            .await
    });
    let note = tokio::time::timeout(CALL_TIMEOUT, notes.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(note.method, "probe.roster");
    assert_eq!(reply.await.unwrap().unwrap(), json!({ "pane": "w1:p1" }));
    assert!(
        Arc::try_unwrap(client)
            .unwrap()
            .try_next_notification()
            .is_none()
    );
}
