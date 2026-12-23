//! Front door black box over a real socket (task 3.10 a): `/ws` tiers,
//! Origin/Host rules, TC-EGRESS-01, frame limit, the gated sockets and the
//! HTTP routes, against `pa_server::FrontDoor` on 127.0.0.1:0.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use pa_server::egress::{COMPANY_PRIVATE_TYPES, NoCompanyView, TERMINAL_SESSION_TYPES};
use pa_server::ingress::PendingIngress;
use pa_server::{
    Extensions, FrontDoor, FrontDoorConfig, MAX_READ_ONLY_WS_SOCKETS, MAX_WS_MESSAGE_BYTES,
    MAX_WS_SOCKETS, ProofFiles,
};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tower::ServiceExt;

const TOKEN: &str = "tok-0123456789abcdef-test";
const WAIT: Duration = Duration::from_secs(5);

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

fn door(static_dir: Option<PathBuf>) -> FrontDoor {
    FrontDoor::new(door_config(static_dir))
}

fn door_config(static_dir: Option<PathBuf>) -> FrontDoorConfig {
    FrontDoorConfig {
        token: TOKEN.to_owned(),
        bind_host: "127.0.0.1".to_owned(),
        allowed_hosts: vec!["proxy.example".to_owned()],
        static_dir,
        ingress: Arc::new(PendingIngress::new("Terminal pending.".to_owned())),
        view_source: Arc::new(NoCompanyView),
    }
}

async fn serve(door: &FrontDoor) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = door.router();
    tokio::spawn(async move { axum::serve(listener, router).await });
    port
}

struct Opts<'a> {
    path: &'a str,
    token: Option<&'a str>,
    origin: Option<String>,
    host: Option<String>,
}

fn opts(path: &str) -> Opts<'_> {
    Opts {
        path,
        token: Some(TOKEN),
        origin: None,
        host: None,
    }
}

async fn connect(port: u16, o: Opts<'_>) -> Ws {
    let query = o.token.map_or_default(|t| format!("?token={t}"));
    let mut request = format!("ws://127.0.0.1:{port}{}{query}", o.path)
        .into_client_request()
        .unwrap();
    if let Some(origin) = o.origin {
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
    }
    if let Some(host) = o.host {
        request.headers_mut().insert("host", host.parse().unwrap());
    }
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

async fn next_json(ws: &mut Ws) -> Value {
    loop {
        let frame = tokio::time::timeout(WAIT, ws.next())
            .await
            .expect("a frame")
            .expect("open")
            .unwrap();
        if let Message::Text(text) = frame {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

async fn close_of(ws: &mut Ws) -> (u16, String) {
    loop {
        match tokio::time::timeout(WAIT, ws.next())
            .await
            .expect("a close")
        {
            Some(Ok(Message::Close(Some(frame)))) => {
                return (u16::from(frame.code), frame.reason.to_string());
            }
            Some(Ok(Message::Close(None))) | None => return (1005, String::new()),
            Some(Err(error)) => return (0, error.to_string()),
            Some(Ok(_)) => {}
        }
    }
}

async fn office_access(ws: &mut Ws) -> bool {
    ws.send(Message::text(json!({ "type": "webviewReady" }).to_string()))
        .await
        .unwrap();
    let first = next_json(ws).await;
    assert_eq!(first["type"], "officeAccess");
    first["readOnly"].as_bool().unwrap()
}

#[tokio::test]
async fn ws_tiers_follow_design_6b() {
    let door = door(None);
    let port = serve(&door).await;
    let host = Some(format!("127.0.0.1:{port}"));
    assert!(
        !office_access(&mut connect(port, opts("/ws")).await).await,
        "the token is privileged"
    );
    for token in [Some("wrong-token-00000000"), None] {
        let mut ws = connect(
            port,
            Opts {
                token,
                ..opts("/ws")
            },
        )
        .await;
        assert!(
            office_access(&mut ws).await,
            "a wrong or missing token is read-only"
        );
        assert_eq!(next_json(&mut ws).await["type"], "providerCapabilities");
        let availability = next_json(&mut ws).await;
        assert_eq!(availability["available"], false);
        // Still open: a refusal is answered, never a close.
        ws.send(Message::text(
            json!({ "type": "fleetRequest", "requestId": "r1" }).to_string(),
        ))
        .await
        .unwrap();
        assert_eq!(next_json(&mut ws).await["code"], "forbidden");
    }
    let untrusted = Opts {
        host: Some(format!("evil.example:{port}")),
        ..opts("/ws")
    };
    assert!(
        office_access(&mut connect(port, untrusted).await).await,
        "an unlisted Host is read-only"
    );
    let rebound = Opts {
        host: Some(format!("rebound.example:{port}")),
        origin: Some(format!("http://rebound.example:{port}")),
        ..opts("/ws")
    };
    assert!(
        office_access(&mut connect(port, rebound).await).await,
        "a rebound page is read-only"
    );
    let proxied = Opts {
        host: Some("proxy.example".to_owned()),
        origin: Some("https://proxy.example".to_owned()),
        ..opts("/ws")
    };
    assert!(
        !office_access(&mut connect(port, proxied).await).await,
        "an --allowed-host name is privileged"
    );
    let same_origin = Opts {
        origin: Some(format!("http://127.0.0.1:{port}")),
        host,
        ..opts("/ws")
    };
    assert!(!office_access(&mut connect(port, same_origin).await).await);
}

#[tokio::test]
async fn foreign_origin_closes_ws_with_4003() {
    let door = door(None);
    let port = serve(&door).await;
    for (origin, token) in [
        ("http://evil.example", Some(TOKEN)),
        ("null", Some(TOKEN)),
        ("http://127.0.0.1:1", Some(TOKEN)),
        ("http://evil.example", None),
    ] {
        let mut ws = connect(
            port,
            Opts {
                token,
                origin: Some(origin.to_owned()),
                ..opts("/ws")
            },
        )
        .await;
        assert_eq!(
            close_of(&mut ws).await,
            (4003, "forbidden origin".to_owned()),
            "{origin}"
        );
    }
}

/// TC-EGRESS-01: a read-only browser receives no private type.
#[tokio::test]
async fn read_only_browser_receives_no_private_type() {
    let door = door(None);
    let port = serve(&door).await;
    let mut read_only = connect(
        port,
        Opts {
            token: None,
            ..opts("/ws")
        },
    )
    .await;
    let mut privileged = connect(port, opts("/ws")).await;
    assert!(office_access(&mut read_only).await);
    assert!(!office_access(&mut privileged).await);
    // providerCapabilities and terminalAvailability follow officeAccess.
    for _ in 0..2 {
        let _ = next_json(&mut read_only).await;
        let _ = next_json(&mut privileged).await;
    }
    let hub = door.hub();
    for kind in COMPANY_PRIVATE_TYPES
        .iter()
        .chain(TERMINAL_SESSION_TYPES.iter())
    {
        hub.broadcast(&json!({ "type": kind, "sessionId": "s1", "requestId": "r" }));
    }
    hub.broadcast(&json!({ "type": "agentStatus", "workspacePath": "C:/w", "id": 1 }));
    hub.broadcast(&json!({ "type": "agentCreated", "id": 7 }));
    let first = next_json(&mut read_only).await;
    assert_eq!(
        first,
        json!({ "type": "agentCreated", "id": 7 }),
        "the first frame a read-only socket gets is the office one"
    );
    // The privileged socket gets the company types (terminal frames need a lease).
    for kind in COMPANY_PRIVATE_TYPES {
        assert_eq!(next_json(&mut privileged).await["type"], kind);
    }
    assert_eq!(next_json(&mut privileged).await["type"], "agentCreated");
}

#[tokio::test]
async fn a_message_over_the_limit_closes_only_that_socket() {
    let door = door(None);
    let port = serve(&door).await;
    let mut ws = connect(port, opts("/ws")).await;
    let big = "x".repeat(MAX_WS_MESSAGE_BYTES + 1);
    let _ = ws.send(Message::text(big)).await;
    let (code, _) = close_of(&mut ws).await;
    assert!(
        [u16::from(CloseCode::Size), 0, 1005].contains(&code),
        "closed, got {code}"
    );
    assert!(
        !office_access(&mut connect(port, opts("/ws")).await).await,
        "the server keeps serving"
    );
}

#[tokio::test]
async fn terminal_and_share_sockets_keep_their_gates() {
    let door = door(None);
    let port = serve(&door).await;
    for token in [None, Some("wrong-token-00000000")] {
        let mut ws = connect(
            port,
            Opts {
                token,
                ..opts("/terminal/1")
            },
        )
        .await;
        assert_eq!(close_of(&mut ws).await, (4001, "unauthorized".to_owned()));
    }
    let foreign = Opts {
        origin: Some("http://evil.example".to_owned()),
        ..opts("/terminal/1")
    };
    assert_eq!(
        close_of(&mut connect(port, foreign).await).await,
        (4003, "forbidden origin".to_owned())
    );
    let unlisted = Opts {
        host: Some("evil.example".to_owned()),
        ..opts("/terminal/1")
    };
    assert_eq!(
        close_of(&mut connect(port, unlisted).await).await,
        (4003, "forbidden origin".to_owned())
    );
    assert_eq!(
        close_of(&mut connect(port, opts("/terminal/1")).await).await,
        (4004, "no terminal for agent".to_owned())
    );
    let share = "/share-ws/contract-unknown-link-0001";
    assert_eq!(
        close_of(
            &mut connect(
                port,
                Opts {
                    token: None,
                    ..opts(share)
                }
            )
            .await
        )
        .await,
        (4404, "unknown link".to_owned())
    );
    let foreign_share = Opts {
        token: None,
        origin: Some("http://evil.example".to_owned()),
        ..opts(share)
    };
    assert_eq!(
        close_of(&mut connect(port, foreign_share).await).await,
        (4003, "forbidden origin".to_owned())
    );
}

struct Reply {
    status: StatusCode,
    content_type: String,
    headers: axum::http::HeaderMap,
    body: String,
}

async fn http(
    door: &FrontDoor,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> Reply {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:3197");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = door
        .router()
        .oneshot(builder.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let content_type = headers
        .get("content-type")
        .map_or_default(|v| v.to_str().unwrap().to_owned());
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    Reply {
        status,
        content_type,
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

fn bearer() -> String {
    format!("Bearer {TOKEN}")
}

#[tokio::test]
async fn health_and_hooks() {
    let door = door(None);
    let health = http(&door, "GET", "/api/health", &[], vec![]).await;
    assert_eq!(health.status, StatusCode::OK);
    assert!(health.content_type.starts_with("application/json"));
    let body: Value = serde_json::from_str(&health.body).unwrap();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["pid"], std::process::id());
    assert!(body["uptime"].is_u64());
    assert_eq!(body.as_object().unwrap().len(), 3);

    let auth = bearer();
    let ok = http(
        &door,
        "POST",
        "/api/hooks/claude",
        &[
            ("authorization", &auth),
            ("content-type", "application/json"),
        ],
        b"{}".to_vec(),
    )
    .await;
    assert_eq!((ok.status, ok.body.as_str()), (StatusCode::OK, "ok"));
    assert!(ok.content_type.starts_with("text/plain"));
    for wrong in [None, Some("Bearer wrong"), Some(TOKEN)] {
        let headers: Vec<(&str, &str)> = wrong.map_or_default(|w| vec![("authorization", w)]);
        let refused = http(&door, "POST", "/api/hooks/claude", &headers, b"{}".to_vec()).await;
        assert_eq!(
            (refused.status, refused.body.as_str()),
            (StatusCode::UNAUTHORIZED, "unauthorized")
        );
    }
    let query = format!("/api/hooks/claude?token={TOKEN}");
    assert_eq!(
        http(&door, "POST", &query, &[], vec![]).await.status,
        StatusCode::UNAUTHORIZED
    );
    let bad = http(
        &door,
        "POST",
        "/api/hooks/Bad_Id",
        &[("authorization", &auth)],
        b"{}".to_vec(),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let large = http(
        &door,
        "POST",
        "/api/hooks/claude",
        &[("authorization", &auth)],
        vec![b' '; 65_537],
    )
    .await;
    assert_eq!(large.status, StatusCode::PAYLOAD_TOO_LARGE);
}

/// A front door whose library knows the proof `known`, a file at `path`.
fn door_with_proof(path: PathBuf) -> FrontDoor {
    let proofs: ProofFiles = Arc::new(move |id| {
        let found = (id == "known").then(|| path.clone());
        Box::pin(async move { found })
    });
    FrontDoor::with_extensions(
        door_config(None),
        Extensions {
            proofs: Some(proofs),
            ..Extensions::default()
        },
    )
}

#[tokio::test]
async fn a_proof_the_library_found_is_sent_with_its_type() {
    let file = std::env::temp_dir().join(format!("pa-proof-{}.png", std::process::id()));
    std::fs::write(&file, "pixels").unwrap();
    let door = door_with_proof(file.clone());
    let auth = bearer();
    let auth = [("authorization", auth.as_str())];
    let known = "/api/library/proofs/known";
    let sent = http(&door, "GET", known, &auth, vec![]).await;
    assert_eq!(sent.status, StatusCode::OK);
    assert_eq!(sent.content_type, "image/png");
    assert_eq!(sent.body, "pixels");
    let refused = http(&door, "GET", known, &[], vec![]).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let unknown = http(&door, "GET", "/api/library/proofs/other", &auth, vec![]).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    // Deleted after the search.
    std::fs::remove_file(&file).unwrap();
    let gone = http(&door, "GET", known, &auth, vec![]).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    assert_eq!(
        serde_json::from_str::<Value>(&gone.body).unwrap(),
        json!({ "error": "Không tìm thấy tệp minh chứng." })
    );
}

#[tokio::test]
async fn bearer_routes_refuse_first_and_unported_ones_say_so() {
    let door = door(None);
    for (method, route, body) in [
        (
            "GET",
            "/api/agent/status",
            json!({ "error": "unauthorized" }),
        ),
        ("GET", "/api/agent/task", json!({ "error": "unauthorized" })),
        (
            "POST",
            "/api/agent/report",
            json!({ "error": "unauthorized" }),
        ),
        (
            "GET",
            "/api/library/proofs/contract-proof",
            json!({ "error": "Không có quyền truy cập." }),
        ),
        (
            "POST",
            "/api/voice/transcribe",
            json!({ "error": "unauthorized" }),
        ),
        (
            "POST",
            "/api/voice/capture",
            json!({ "error": "unauthorized" }),
        ),
    ] {
        let refused = http(&door, method, route, &[], vec![]).await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED, "{route}");
        assert_eq!(
            serde_json::from_str::<Value>(&refused.body).unwrap(),
            body,
            "{route}"
        );
    }
    let auth = bearer();
    let proof = http(
        &door,
        "GET",
        "/api/library/proofs/contract-missing",
        &[("authorization", &auth)],
        vec![],
    )
    .await;
    assert_eq!(proof.status, StatusCode::NOT_FOUND);
    assert_eq!(
        serde_json::from_str::<Value>(&proof.body).unwrap(),
        json!({ "error": "Không tìm thấy tệp minh chứng." })
    );
    for (method, route) in [
        ("GET", "/api/agent/status"),
        ("POST", "/api/voice/transcribe"),
    ] {
        let pending = http(&door, method, route, &[("authorization", &auth)], vec![]).await;
        assert_eq!(pending.status, StatusCode::NOT_IMPLEMENTED, "{route}");
        assert!(
            pending.body.contains("--engine node"),
            "{route}: {}",
            pending.body
        );
    }
    let unknown_share = http(
        &door,
        "GET",
        "/share/contract-unknown-link-0001",
        &[],
        vec![],
    )
    .await;
    assert_eq!(unknown_share.status, StatusCode::NOT_FOUND);
    assert!(unknown_share.content_type.starts_with("text/html"));
    assert_eq!(
        unknown_share.headers.get("cache-control").unwrap(),
        "no-store"
    );
    assert_eq!(
        http(&door, "GET", "/share/short", &[], vec![]).await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn cors_echoes_any_origin_like_fastify_cors() {
    let door = door(None);
    let preflight = http(
        &door,
        "OPTIONS",
        "/api/health",
        &[
            ("origin", "http://evil.example"),
            ("access-control-request-method", "GET"),
        ],
        vec![],
    )
    .await;
    assert_eq!(preflight.status, StatusCode::NO_CONTENT);
    assert_eq!(
        preflight
            .headers
            .get("access-control-allow-origin")
            .unwrap(),
        "http://evil.example"
    );
    assert_eq!(
        preflight
            .headers
            .get("access-control-allow-methods")
            .unwrap(),
        "GET,HEAD,POST"
    );
    let invalid = http(&door, "OPTIONS", "/api/health", &[], vec![]).await;
    assert_eq!(
        (invalid.status, invalid.body.as_str()),
        (StatusCode::BAD_REQUEST, "Invalid Preflight Request")
    );
    let simple = http(
        &door,
        "GET",
        "/api/health",
        &[("origin", "http://evil.example")],
        vec![],
    )
    .await;
    assert_eq!(
        simple.headers.get("access-control-allow-origin").unwrap(),
        "http://evil.example"
    );
}

#[tokio::test]
async fn the_spa_falls_back_to_index_and_never_leaves_its_folder() {
    let root = std::env::temp_dir().join(format!("pa-server-spa-{}", std::process::id()));
    let webview = root.join("webview");
    std::fs::create_dir_all(webview.join("assets")).unwrap();
    std::fs::write(webview.join("index.html"), "<div id=\"root\"></div>").unwrap();
    std::fs::write(webview.join("assets").join("app.js"), "console.log(1)").unwrap();
    std::fs::write(root.join("secret.txt"), "SECRET").unwrap();
    let door = door(Some(webview));
    for (method, route) in [
        ("GET", "/"),
        ("GET", "/api/does-not-exist"),
        ("POST", "/does-not-exist"),
        ("GET", "/some/deep/route"),
    ] {
        let page = http(&door, method, route, &[], vec![]).await;
        assert_eq!(page.status, StatusCode::OK, "{method} {route}");
        assert!(page.body.contains("<div id=\"root\">"), "{method} {route}");
    }
    let asset = http(&door, "GET", "/assets/app.js", &[], vec![]).await;
    assert_eq!(
        (asset.status, asset.body.as_str()),
        (StatusCode::OK, "console.log(1)")
    );
    for attack in [
        "/..%2fsecret.txt",
        "/%2e%2e/secret.txt",
        "/..%5csecret.txt",
        "/assets/..%2f..%2fsecret.txt",
        "/assets/%2e%2e%5c%2e%2e%5csecret.txt",
    ] {
        let page = http(&door, "GET", attack, &[], vec![]).await;
        assert!(
            !page.body.contains("SECRET"),
            "{attack} escaped the SPA folder"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn without_the_spa_unknown_routes_are_fastify_404s() {
    let door = door(None);
    let missing = http(&door, "POST", "/does-not-exist", &[], vec![]).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(
        serde_json::from_str::<Value>(&missing.body).unwrap(),
        json!({ "message": "Route POST:/does-not-exist not found", "error": "Not Found", "statusCode": 404 })
    );
}

fn spa_root(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("pa-server-spa-{name}-{}", std::process::id()));
    let webview = root.join("webview");
    std::fs::create_dir_all(webview.join("assets")).unwrap();
    std::fs::write(webview.join("index.html"), "<div id=\"root\"></div>").unwrap();
    std::fs::write(webview.join("assets").join("app.js"), "console.log(1)").unwrap();
    (root, webview)
}

/// A revalidated asset is a 304, never the SPA page under a JS URL.
#[tokio::test]
async fn conditional_asset_requests_get_304_not_the_spa() {
    let (root, webview) = spa_root("cond");
    let door = door(Some(webview));
    let first = http(&door, "GET", "/assets/app.js", &[], vec![]).await;
    let modified = first
        .headers
        .get("last-modified")
        .expect("ServeDir sends Last-Modified")
        .to_str()
        .unwrap()
        .to_owned();
    let again = http(
        &door,
        "GET",
        "/assets/app.js",
        &[("if-modified-since", &modified)],
        vec![],
    )
    .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(
        !again.body.contains("root"),
        "the SPA page never answers an asset URL"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A socket that stops reading is dropped once its queue passes the byte budget;
/// the board keeps serving everyone else.
#[tokio::test]
async fn a_reader_that_stops_reading_is_dropped() {
    let door = door(None);
    let port = serve(&door).await;
    let mut stuck = connect(port, opts("/ws")).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let chunk = "y".repeat(1024 * 1024);
    let hub = door.hub();
    for _ in 0..96 {
        hub.broadcast(&json!({ "type": "agentCreated", "pad": chunk }));
    }
    let mut received = 0;
    loop {
        match tokio::time::timeout(Duration::from_secs(20), stuck.next())
            .await
            .expect("the socket ends")
        {
            Some(Ok(Message::Text(_))) => received += 1,
            Some(Ok(_)) => {}
            Some(Err(_)) | None => break,
        }
    }
    assert!(
        received < 96,
        "a stalled reader is cut off, got all {received}"
    );
    assert!(!office_access(&mut connect(port, opts("/ws")).await).await);
}

/// A close the client starts gets the closing handshake back (wasClean in a browser).
#[tokio::test]
async fn a_client_close_is_answered_with_a_close() {
    let door = door(None);
    let port = serve(&door).await;
    let mut ws = connect(port, opts("/ws")).await;
    ws.send(Message::Close(None)).await.unwrap();
    let reply = tokio::time::timeout(WAIT, ws.next())
        .await
        .expect("a reply");
    assert!(
        matches!(reply, Some(Ok(Message::Close(_)))),
        "got {reply:?}"
    );
}

/// Opens a `/ws` socket and waits for its `officeAccess`, so the server counted it.
async fn open_counted(port: u16, token: Option<&str>) -> Ws {
    let mut ws = connect(
        port,
        Opts {
            token,
            ..opts("/ws")
        },
    )
    .await;
    assert_eq!(office_access(&mut ws).await, token.is_none());
    ws
}

/// The close code a socket over the cap gets before any message.
async fn refused(port: u16, token: Option<&str>) -> u16 {
    let mut ws = connect(
        port,
        Opts {
            token,
            ..opts("/ws")
        },
    )
    .await;
    close_of(&mut ws).await.0
}

/// TC-WS-CAP-01 (CWE-770): `/ws` holds at most `MAX_WS_SOCKETS` sockets, read-only ones at most
/// `MAX_READ_ONLY_WS_SOCKETS`; one over is closed with 1013 before it subscribes, a privileged
/// socket still gets in while the read-only share is full, and a closed socket frees its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_socket_caps_close_the_extra_socket_with_1013() {
    let door = door(None);
    let port = serve(&door).await;
    let mut open = Vec::new();
    for _ in 0..MAX_READ_ONLY_WS_SOCKETS {
        open.push(open_counted(port, None).await);
    }
    assert_eq!(refused(port, None).await, 1013, "read-only share full");
    for _ in MAX_READ_ONLY_WS_SOCKETS..MAX_WS_SOCKETS {
        open.push(open_counted(port, Some(TOKEN)).await);
    }
    assert_eq!(refused(port, Some(TOKEN)).await, 1013, "every socket taken");
    let mut first = open.swap_remove(0);
    first.close(None).await.unwrap();
    let _ = close_of(&mut first).await;
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let mut ws = connect(port, opts("/ws")).await;
        // A refused socket is closed at once; an admitted one stays quiet until it speaks.
        if tokio::time::timeout(Duration::from_millis(300), ws.next())
            .await
            .is_err()
        {
            assert!(
                !office_access(&mut ws).await,
                "a closed socket frees its place"
            );
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "a closed socket frees its place"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
