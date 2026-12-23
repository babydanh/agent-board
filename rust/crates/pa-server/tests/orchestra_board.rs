//! The Board behind the page of the app: found by its discovery files, reached through the app's own
//! address, never a second one next to a live one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use std::path::Path;
use std::time::Duration;

use pa_server::engine::{Launch, run_with};
use pa_server::orchestra::{BoardSettings, Engine};
use serde_json::{Value, json};
use support::{Lab, WAIT, ask};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// An app that looks for a Board and has the engine `program` to start one.
async fn app(program: Option<&str>) -> Lab {
    let lab = Lab::with(|config| {
        config.board = Some(BoardSettings {
            engine: program.map(|program| Engine {
                program: program.into(),
                dist: config.static_dir.clone(),
                args: Vec::new(),
            }),
            port: 0,
        });
    })
    .await;
    let page = lab.root.join("dist").join("canvas.html");
    std::fs::write(page, "<!doctype html>canvas").unwrap();
    lab
}

/// A real Board on the lab's home, in this process.
async fn board(lab: &Lab) -> (oneshot::Sender<()>, JoinHandle<i32>) {
    let home = lab.root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let project = lab.root.join("project").to_string_lossy().into_owned();
    let argv = ["--no-browser-reaper", "--workspace", &project];
    let launch = Launch {
        argv: argv.map(str::to_owned).to_vec(),
        home: home.clone(),
        dist_root: lab.root.join("no-dist"),
    };
    let (stop, stopped) = oneshot::channel::<()>();
    let running = tokio::spawn(run_with(launch, async move {
        let _ = stopped.await;
    }));
    appears(&home.join(".pixel-agents").join("server.json")).await;
    (stop, running)
}

async fn appears(path: &Path) {
    let waited = tokio::time::timeout(WAIT, async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    });
    waited.await.unwrap();
}

/// The first message of the Board's socket, asked for through the app; else the refused status.
async fn first(lab: &Lab, token: &str, origin: Option<&str>) -> Result<Value, u16> {
    let port = lab.server.port;
    let url = format!("ws://127.0.0.1:{port}/ws?token={token}");
    let mut request = url.into_client_request().unwrap();
    if let Some(origin) = origin {
        let origin = origin.parse().unwrap();
        request.headers_mut().insert("origin", origin);
    }
    let mut ws = match tokio_tungstenite::connect_async(request).await {
        Ok((ws, _)) => ws,
        Err(Error::Http(answer)) => return Err(answer.status().as_u16()),
        Err(error) => panic!("{error}"),
    };
    ask(&mut ws, "1", &json!({ "type": "webviewReady" })).await;
    Ok(support::next(&mut ws).await)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_board_answers_through_the_address_of_the_app() {
    let lab = app(None).await;
    let (stop, running) = board(&lab).await;
    let own = format!("http://127.0.0.1:{}", lab.server.port);
    let hello = first(&lab, lab.token(), Some(&own)).await.unwrap();
    assert_eq!(hello["type"], "officeAccess");
    assert_eq!(hello["readOnly"], false);

    assert_eq!(first(&lab, "wrong", None).await, Err(401));
    let foreign = Some("http://evil.example");
    assert_eq!(first(&lab, lab.token(), foreign).await, Err(403));

    let bare = "POST /api/voice/transcribe HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: 0\r\n";
    let refused = lab.http(&format!("{bare}\r\n")).await;
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    let bearer = format!("{bare}Authorization: Bearer {}\r\n\r\n", lab.token());
    let taken = lab.http(&bearer).await;
    assert!(taken.starts_with("HTTP/1.1 400"), "{taken}");

    // What the Board says about keeping an answer stays as it said it.
    let link = lab.get("/share/unknown-link-0001x").await;
    assert!(link.starts_with("HTTP/1.1 404"), "{link}");
    assert!(link.contains("cache-control: no-store"), "{link}");

    stop.send(()).unwrap();
    running.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_started_again_is_found_again() {
    let lab = app(None).await;
    let (stop, running) = board(&lab).await;
    first(&lab, lab.token(), None).await.unwrap();
    stop.send(()).unwrap();
    running.await.unwrap();
    assert_eq!(first(&lab, lab.token(), None).await, Err(502));
    let (stop, running) = board(&lab).await;
    first(&lab, lab.token(), None).await.unwrap();
    stop.send(()).unwrap();
    running.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_board_that_does_not_answer_gets_no_second_one() {
    let lab = app(Some("no-such-engine")).await;
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    silent_board(&lab, u64::try_from(now).unwrap());
    let found = lab.server.board().unwrap().find().await;
    assert!(found.unwrap_err().contains("không trả lời"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_left_by_a_board_whose_pid_is_now_another_process_is_no_board() {
    let lab = app(None).await;
    silent_board(&lab, 1);
    assert!(lab.server.board().unwrap().find().await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_link_starts_no_board_and_tells_nothing() {
    let lab = app(Some("no-such-engine")).await;
    let request = "GET /share/x HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    let answer = lab.http(request).await;
    assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
    assert!(answer.ends_with("Không mở được liên kết."), "{answer}");
}

/// The files of a Board with this test's own pid, at an address where nothing listens.
fn silent_board(lab: &Lab, started_at: u64) {
    let servers = lab.root.join("home/.pixel-agents/servers");
    std::fs::create_dir_all(&servers).unwrap();
    let closed = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let pid = std::process::id();
    let entry = json!({
        "port": port, "pid": pid, "token": "tok-0123456789abcdef", "startedAt": started_at,
        "servesSpa": true, "protocol": 1,
    });
    let file = servers.join(format!("{pid}-{port}.json"));
    std::fs::write(file, entry.to_string()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_page_is_the_canvas_and_the_rest_of_the_board_stays_shut() {
    let lab = app(None).await;
    let get =
        |path: &str| format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    assert!(lab.http(&get("/")).await.ends_with("canvas"));
    // The hooks and the agents' own routes belong to the Board's address alone.
    let hooks = lab.http(&get("/api/agent/status")).await;
    assert!(hooks.starts_with("HTTP/1.1 404"), "{hooks}");
}
