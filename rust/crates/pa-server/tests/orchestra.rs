//! The Orchestra server over real sockets, with the fake claude.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use pa_server::orchestra::{Config, MAX_SOCKETS, Running, serve};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const WAIT: Duration = Duration::from_secs(15);

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Lab {
    root: PathBuf,
    server: Running,
}

fn config(root: &std::path::Path) -> Config {
    Config {
        port: 0,
        home: root.join("home"),
        static_dir: root.join("dist"),
        claude: env!("CARGO_BIN_EXE_pa-server-fake-claude").into(),
        extra_args: Vec::new(),
        idle: Duration::from_mins(1),
    }
}

impl Lab {
    async fn new() -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-server-orchestra-{id}"));
        std::fs::create_dir_all(root.join("dist").join("assets")).unwrap();
        std::fs::create_dir_all(root.join("project")).unwrap();
        std::fs::write(root.join("dist").join("index.html"), "<!doctype html>page").unwrap();
        std::fs::write(root.join("dist").join("assets").join("a.js"), "let a").unwrap();
        std::fs::write(root.join("secret.txt"), "secret").unwrap();
        let server = serve(config(&root)).await.unwrap();
        Self { root, server }
    }

    fn token(&self) -> &str {
        self.server.token_url.split_once("?token=").unwrap().1
    }

    async fn dial(&self, token: &str, headers: &[(&'static str, &str)]) -> Result<Ws, Error> {
        let port = self.server.port;
        let url = format!("ws://127.0.0.1:{port}/ws/orchestra?token={token}");
        let mut request = url.into_client_request().unwrap();
        for (name, value) in headers {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
        Ok(tokio_tungstenite::connect_async(request).await?.0)
    }

    async fn connect(&self) -> Ws {
        self.dial(self.token(), &[]).await.unwrap()
    }

    /// A socket past its snapshot, with one conductor.
    async fn with_conductor(&self) -> Ws {
        let mut ws = self.connect().await;
        assert_eq!(
            next(&mut ws).await,
            json!({ "type": "snapshot", "orchestras": [] })
        );
        let folder = self.root.join("project");
        ask(
            &mut ws,
            "create",
            &json!({ "type": "create", "name": "Cáo", "folder": folder }),
        )
        .await;
        assert_eq!(
            until(&mut ws, |m| m["type"] == "ack").await["commandId"],
            "create"
        );
        ws
    }

    async fn http(&self, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", self.server.port))
            .await
            .unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        tokio::time::timeout(WAIT, stream.read_to_end(&mut answer))
            .await
            .unwrap()
            .unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }

    async fn get(&self, path: &str) -> String {
        self.http(&format!(
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        ))
        .await
    }

    async fn end(self) {
        self.server.shutdown().await;
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

fn refused_with(result: Result<Ws, Error>) -> u16 {
    match result {
        Err(Error::Http(response)) => response.status().as_u16(),
        other => panic!("not refused: {other:?}"),
    }
}

async fn next(ws: &mut Ws) -> Value {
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

async fn until(ws: &mut Ws, mut wanted: impl FnMut(&Value) -> bool) -> Value {
    loop {
        let message = next(ws).await;
        if wanted(&message) {
            return message;
        }
    }
}

async fn ask(ws: &mut Ws, id: &str, command: &Value) {
    let mut command = command.clone();
    command["commandId"] = json!(id);
    ws.send(Message::text(command.to_string())).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_needs_the_token_this_origin_and_a_loopback_host() {
    let lab = Lab::new().await;
    let own = format!("http://127.0.0.1:{}", lab.server.port);
    assert_eq!(refused_with(lab.dial("", &[]).await), 401);
    assert_eq!(
        refused_with(lab.dial("wrong-token-0000000", &[]).await),
        401
    );
    assert_eq!(
        refused_with(
            lab.dial(lab.token(), &[("origin", "http://evil.example")])
                .await
        ),
        403
    );
    assert_eq!(
        refused_with(lab.dial(lab.token(), &[("origin", "null")]).await),
        403
    );
    let rebound = [("host", "evil.example"), ("origin", "http://evil.example")];
    assert_eq!(refused_with(lab.dial(lab.token(), &rebound).await), 403);
    let mut ws = lab.dial(lab.token(), &[("origin", &own)]).await.unwrap();
    assert_eq!(next(&mut ws).await["type"], "snapshot");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sockets_past_the_cap_are_refused_until_one_leaves() {
    let lab = Lab::new().await;
    let mut open = Vec::new();
    for _ in 0..MAX_SOCKETS {
        open.push(lab.connect().await);
    }
    assert_eq!(refused_with(lab.dial(lab.token(), &[]).await), 503);
    drop(open.pop());
    let end = Instant::now() + WAIT;
    while lab.dial(lab.token(), &[]).await.is_err() {
        assert!(Instant::now() < end, "the place is never free");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_frame_over_the_limit_ends_the_socket() {
    let lab = Lab::new().await;
    let mut ws = lab.connect().await;
    next(&mut ws).await;
    let _ = ws.send(Message::text("x".repeat(64 * 1024 + 1))).await;
    let end = tokio::time::timeout(WAIT, async {
        while let Some(Ok(frame)) = ws.next().await {
            if frame.is_close() {
                break;
            }
        }
    });
    end.await.expect("closed");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_answered_by_two_clients_is_sent_once() {
    let lab = Lab::new().await;
    let mut one = lab.with_conductor().await;
    let mut two = lab.connect().await;
    assert_eq!(next(&mut two).await["orchestras"][0]["name"], "Cáo");
    ask(
        &mut one,
        "s",
        &json!({ "type": "send", "id": "o1", "text": "ASK git push" }),
    )
    .await;
    let asking = |m: &Value| m["orchestra"]["ask"].is_object();
    let ask_id = until(&mut two, asking).await["orchestra"]["ask"]["id"].clone();
    let answer = json!({ "type": "answer", "id": "o1", "askId": ask_id, "values": ["allow"] });
    ask(&mut one, "a1", &answer).await;
    ask(&mut two, "a2", &answer).await;
    let reply = |m: &Value| m["type"] == "ack" && m["commandId"] != "s" || m["type"] == "refused";
    let mut replies = [until(&mut one, reply).await, until(&mut two, reply).await];
    replies.sort_by_key(|m| m["type"].to_string());
    assert_eq!(
        (&replies[0]["type"], &replies[1]["type"]),
        (&json!("ack"), &json!("refused"))
    );
    assert_eq!(replies[1]["message"], "Câu hỏi này đã xong");
    until(&mut one, |m| m["orchestra"]["state"] == "idle").await;
    let answers = std::fs::read_to_string(lab.root.join("project").join("answers.log")).unwrap();
    assert_eq!(answers.lines().count(), 1);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jobs_log_goes_only_to_the_socket_that_opened_it() {
    let lab = Lab::new().await;
    let stream = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../contract/orchestra/claude-stream.jsonl"
    );
    let mut one = lab.with_conductor().await;
    let mut two = lab.connect().await;
    ask(
        &mut one,
        "s",
        &json!({ "type": "send", "id": "o1", "text": format!("REPLAY {stream}") }),
    )
    .await;
    let asking = until(&mut one, |m| m["orchestra"]["ask"].is_object()).await;
    let job = asking["orchestra"]["jobs"][0]["id"].clone();
    ask(
        &mut one,
        "l",
        &json!({ "type": "openLog", "id": "o1", "jobId": job }),
    )
    .await;
    let first = until(&mut one, |m| m["type"] == "log").await;
    assert_eq!((&first["reset"], &first["jobId"]), (&json!(true), &job));
    let values = json!({ "type": "answer", "id": "o1", "askId": asking["orchestra"]["ask"]["id"], "values": ["A"] });
    ask(&mut one, "a", &values).await;
    let mut lines = first["lines"].as_array().unwrap().clone();
    while lines.len() < 3 {
        let more = until(&mut one, |m| m["type"] == "log").await;
        assert_eq!(more["reset"], false);
        lines.extend(more["lines"].as_array().unwrap().clone());
    }
    assert_eq!(
        lines
            .iter()
            .map(|l| l["seq"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    until(&mut two, |m| {
        assert_ne!(m["type"], "log");
        m["orchestra"]["state"] == "idle"
    })
    .await;
    // Closed: what comes later stays away.
    ask(
        &mut one,
        "c",
        &json!({ "type": "closeLog", "id": "o1", "jobId": job }),
    )
    .await;
    until(&mut one, |m| m["commandId"] == "c").await;
    ask(
        &mut one,
        "s2",
        &json!({ "type": "send", "id": "o1", "text": "ECHO x", "jobId": job }),
    )
    .await;
    until(&mut one, |m| {
        assert_ne!(m["type"], "log");
        m["commandId"] == "s2"
    })
    .await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_come_at_most_ten_times_a_second() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let mut other = lab.connect().await;
    next(&mut other).await;
    let start = Instant::now();
    for n in 0..200 {
        ask(
            &mut ws,
            "r",
            &json!({ "type": "rename", "id": "o1", "name": format!("tên {n}") }),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    let mut updates = 0;
    until(&mut other, |m| {
        updates += 1;
        m["orchestra"]["name"] == "tên 199"
    })
    .await;
    let allowed = start.elapsed().as_millis() / 100 + 2;
    assert!(updates <= allowed, "{updates} updates, {allowed} allowed");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_it_does_not_know_is_refused_and_noise_is_ignored() {
    let lab = Lab::new().await;
    let mut ws = lab.connect().await;
    next(&mut ws).await;
    for noise in ["not json", "[]", "{}", "{\"type\":\"stop\",\"id\":\"o1\"}"] {
        ws.send(Message::text(noise)).await.unwrap();
    }
    ask(&mut ws, "k", &json!({ "type": "explode" })).await;
    let reply = next(&mut ws).await;
    assert_eq!(
        (&reply["type"], &reply["commandId"]),
        (&json!("refused"), &json!("k"))
    );
    ask(
        &mut ws,
        "k2",
        &json!({ "type": "openLog", "id": "o9", "jobId": "j1" }),
    )
    .await;
    assert_eq!(next(&mut ws).await["message"], "Không thấy việc này");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_is_served_with_a_policy_and_nothing_outside_its_folder() {
    let lab = Lab::new().await;
    let page = lab.get("/?token=whatever").await;
    assert!(
        page.starts_with("HTTP/1.1 200") && page.ends_with("page"),
        "{page}"
    );
    let lower = page.to_lowercase();
    let policy = lower
        .lines()
        .find(|l| l.starts_with("content-security-policy:"))
        .unwrap();
    let script = policy
        .split(';')
        .find(|part| part.contains("script-src"))
        .unwrap();
    assert!(
        script.contains("'self'") && !script.contains("unsafe"),
        "{script}"
    );
    assert!(
        lower.contains("referrer-policy: no-referrer"),
        "the token is in the address"
    );
    assert!(lower.contains("x-content-type-options: nosniff"));
    assert!(lab.get("/assets/a.js").await.ends_with("let a"));
    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/..%2fsecret.txt",
        "/..%5csecret.txt",
        "/assets/..%5c..%5csecret.txt",
        "/assets/../../secret.txt",
        "/missing.js",
    ] {
        let answer = lab.get(path).await;
        assert!(
            !answer.contains("secret") && !answer.starts_with("HTTP/1.1 200"),
            "{path}: {answer}"
        );
    }
    assert!(lab.get("/api/health").await.contains("\"ok\""));
    let rebound = lab
        .http("GET / HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n")
        .await;
    assert!(rebound.starts_with("HTTP/1.1 403"), "{rebound}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_ends_sockets_and_processes_and_frees_the_port() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    ask(
        &mut ws,
        "s",
        &json!({ "type": "send", "id": "o1", "text": "CHILD" }),
    )
    .await;
    let said = until(&mut ws, |m| m["orchestra"]["chat"][1]["text"].is_string()).await;
    let child: u32 = said["orchestra"]["chat"][1]["text"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let port = lab.server.port;
    tokio::time::timeout(WAIT, lab.server.shutdown())
        .await
        .expect("ends");
    let alive = |pid| {
        use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs};
        !matches!(NativeOs.probe(pid), ProbeResult::Absent)
    };
    assert!(!alive(child));
    let rest = tokio::time::timeout(WAIT, async { while let Some(Ok(_)) = ws.next().await {} });
    rest.await.expect("the socket ended");
    std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port is free");
    // The next start knows the conductor; its token is another one.
    let again = serve(config(&lab.root)).await.unwrap();
    let lab = Lab {
        root: lab.root,
        server: again,
    };
    assert_eq!(
        next(&mut lab.connect().await).await["orchestras"][0]["name"],
        "Cáo"
    );
    lab.end().await;
}
