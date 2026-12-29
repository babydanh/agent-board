//! F11 over real sockets: a link that shows one conductor and takes no command.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use futures_util::StreamExt;
use pa_server::orchestra::BoardSettings;
use serde_json::{Value, json};
use support::{Lab, WAIT, Ws, ask, next, until};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

async fn request(ws: &mut Ws, id: &str, name: &str, params: Value) -> Value {
    ask(ws, id, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == id).await
}

/// A conductor that asks to run a command with a secret in it, and its link.
async fn shared() -> (Lab, Ws, String) {
    link(Lab::new().await).await
}

async fn link(lab: Lab) -> (Lab, Ws, String) {
    let mut ws = lab.with_conductor().await;
    let text = "ASK git push https://me:hunter2@host.test/x";
    ask(
        &mut ws,
        "s",
        &json!({ "type": "send", "id": "o1", "text": text }),
    )
    .await;
    until(&mut ws, |m| m["orchestra"]["state"] == "asking").await;
    let params = json!({ "id": "o1", "minutes": 5 });
    let share = request(&mut ws, "h", "share.start", params).await;
    assert_eq!(share["data"]["state"], "on", "{share}");
    assert!(share["data"]["endsAt"].as_i64().unwrap() > 0);
    let url = share["data"]["url"].as_str().unwrap().to_owned();
    (lab, ws, url)
}

fn parts(url: &str) -> (u16, &str) {
    let rest = url.strip_prefix("http://127.0.0.1:").expect("loopback");
    let (port, token) = rest.split_once("/?token=").unwrap();
    (port.parse().unwrap(), token)
}

async fn view(url: &str) -> Ws {
    let (port, token) = parts(url);
    let url = format!("ws://127.0.0.1:{port}/ws/orchestra?token={token}");
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

/// The code the server closes with, past the messages before it.
async fn closed_with(ws: &mut Ws) -> u16 {
    loop {
        let frame = tokio::time::timeout(WAIT, ws.next())
            .await
            .expect("a frame");
        match frame {
            Some(Ok(Message::Close(Some(close)))) => return close.code.into(),
            Some(Ok(_)) => {}
            other => panic!("ended without a close code: {other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_link_shows_one_conductor_with_its_secrets_hidden() {
    let (lab, _ws, url) = shared().await;
    let mut viewer = view(&url).await;
    let snapshot = next(&mut viewer).await;
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["readOnly"], true);
    assert_eq!(snapshot["orchestras"].as_array().unwrap().len(), 1);
    let orchestra = &snapshot["orchestras"][0];
    assert_eq!(orchestra["name"], "Cáo");
    assert_eq!(orchestra["folder"], "project");
    assert_eq!(orchestra["ask"]["detail"], Value::Null, "{snapshot}");
    let text = snapshot.to_string();
    assert!(!text.contains("hunter2"), "{text}");
    assert!(!text.contains(lab.root.to_str().unwrap()), "{text}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_paths_in_the_chat_do_not_name_the_user() {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let image = lab.root.join("home/.pixel-agents/attachments/a.png");
    let source = lab.root.join("project/src/a.rs");
    let text = format!("ECHO {} {}", image.display(), source.display());
    let send = json!({ "type": "send", "id": "o1", "text": text });
    ask(&mut ws, "s", &send).await;
    // The head tells of itself too.
    let rests =
        |m: &serde_json::Value| m["orchestra"]["id"] == "o1" && m["orchestra"]["state"] == "idle";
    until(&mut ws, rests).await;
    let params = json!({ "id": "o1", "minutes": 5 });
    let share = request(&mut ws, "h", "share.start", params).await;
    let mut viewer = view(share["data"]["url"].as_str().unwrap()).await;
    let chat = next(&mut viewer).await["orchestras"][0]["chat"].clone();
    let said = chat[0]["text"].as_str().unwrap().replace('\\', "/");
    assert_eq!(
        said, "ECHO ~/.pixel-agents/attachments/a.png project/src/a.rs",
        "{chat}"
    );
    assert_eq!(chat.as_array().unwrap().len(), 2);
    assert!(!chat.to_string().contains("pa-server-orchestra-"), "{chat}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_command_of_a_viewer_is_refused() {
    let (lab, mut ws, url) = shared().await;
    let mut viewer = view(&url).await;
    let ask_id = next(&mut viewer).await["orchestras"][0]["ask"]["id"].clone();
    let commands = [
        json!({ "type": "answer", "id": "o1", "askId": ask_id, "values": ["allow"] }),
        json!({ "type": "stop", "id": "o1" }),
        json!({ "type": "send", "id": "o1", "text": "ECHO x" }),
        json!({ "type": "openLog", "id": "o1", "jobId": "j1" }),
        json!({ "type": "share.end", "params": { "id": "o1" } }),
        json!({ "type": "open", "topic": "share", "params": { "id": "o1" } }),
        // What was run here, and what came of it.
        json!({ "type": "trace.list", "params": {} }),
        json!({ "type": "trace.read", "params": { "id": "o1:1-1" } }),
    ];
    for (n, command) in commands.iter().enumerate() {
        ask(&mut viewer, &format!("c{n}"), command).await;
        let reply = next(&mut viewer).await;
        assert_eq!(reply["type"], "refused", "{command}: {reply}");
        assert_eq!(reply["commandId"], format!("c{n}"));
    }
    // Nothing happened: the question still waits.
    let again = request(
        &mut ws,
        "s2",
        "share.start",
        json!({ "id": "o1", "minutes": 0 }),
    )
    .await;
    assert_eq!(again["type"], "refused");
    assert!(!lab.root.join("project/answers.log").exists());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_token_opens_only_its_own_door() {
    let (lab, _ws, url) = shared().await;
    let (port, token) = parts(&url);
    assert_ne!(token, lab.token());
    assert_ne!(port, lab.server.port);
    let app = format!("ws://127.0.0.1:{port}/ws/orchestra?token={}", lab.token());
    let mut wrong = tokio_tungstenite::connect_async(app).await.unwrap().0;
    assert_eq!(closed_with(&mut wrong).await, 4404);
    assert!(lab.dial(token, &[]).await.is_err());
    let foreign = lab.server.port;
    let request = format!("ws://127.0.0.1:{port}/ws/orchestra?token={token}");
    let mut request =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(request)
            .unwrap();
    let origin = format!("http://127.0.0.1:{foreign}");
    request
        .headers_mut()
        .insert("origin", origin.parse().unwrap());
    assert!(tokio_tungstenite::connect_async(request).await.is_err());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ending_the_link_closes_the_viewers_and_the_port() {
    let (lab, mut ws, url) = shared().await;
    let open = json!({ "type": "open", "topic": "share", "params": { "id": "o1" } });
    ask(&mut ws, "w", &open).await;
    let mut viewer = view(&url).await;
    next(&mut viewer).await;
    until(&mut ws, |m| m["open"] == "w" && m["data"]["viewers"] == 1).await;
    let end = json!({ "type": "share.end", "params": { "id": "o1" } });
    ask(&mut ws, "e", &end).await;
    // The reply and the push of the closed link come in either order.
    let (mut answered, mut off) = (false, false);
    until(&mut ws, |m| {
        answered |= m["commandId"] == "e" && m["type"] == "ack";
        off |= m["open"] == "w" && m["data"]["state"] == "off";
        answered && off
    })
    .await;
    assert_eq!(
        next(&mut viewer).await,
        json!({ "type": "removed", "id": "o1" })
    );
    assert_eq!(closed_with(&mut viewer).await, 4410);
    let (port, _) = parts(&url);
    tokio::time::timeout(WAIT, async {
        while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the port is free");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_viewer_that_still_talks_hears_why_the_link_ended() {
    let (lab, mut ws, url) = shared().await;
    let mut viewer = view(&url).await;
    next(&mut viewer).await;
    ask(
        &mut ws,
        "e",
        &json!({ "type": "share.end", "params": { "id": "o1" } }),
    )
    .await;
    // What the server has not read when it closes must not cost the close code.
    for n in 0..200 {
        let stop = json!({ "type": "stop", "id": "o1" });
        ask(&mut viewer, &format!("c{n}"), &stop).await;
    }
    assert_eq!(closed_with(&mut viewer).await, 4410);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_takes_eight_viewers_and_ends_with_the_app_or_the_conductor() {
    let (lab, mut ws, url) = shared().await;
    let mut viewers = Vec::new();
    for _ in 0..8 {
        let mut viewer = view(&url).await;
        next(&mut viewer).await;
        viewers.push(viewer);
    }
    assert_eq!(closed_with(&mut view(&url).await).await, 4429);
    // Removing the conductor ends its link.
    ask(&mut ws, "d", &json!({ "type": "remove", "id": "o1" })).await;
    for viewer in &mut viewers {
        assert_eq!(closed_with(viewer).await, 4410);
    }
    lab.end().await;

    let (lab, _ws, url) = shared().await;
    let mut viewer = view(&url).await;
    next(&mut viewer).await;
    lab.end().await;
    let _ = viewer.close(None).await;
    let (port, _) = parts(&url);
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_the_conductor_ends_a_link_nobody_looks_at() {
    let (lab, mut ws, url) = shared().await;
    let open = json!({ "type": "open", "topic": "share", "params": { "id": "o1" } });
    ask(&mut ws, "w", &open).await;
    until(&mut ws, |m| m["open"] == "w" && m["data"]["state"] == "on").await;
    ask(&mut ws, "d", &json!({ "type": "remove", "id": "o1" })).await;
    until(&mut ws, |m| m["open"] == "w" && m["data"]["state"] == "off").await;
    let (port, _) = parts(&url);
    tokio::time::timeout(WAIT, async {
        while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the port is free");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_link_of_an_app_with_a_board_opens_the_conductor_not_the_board() {
    let lab = Lab::with(|config| {
        config.share_dir = config.static_dir.with_file_name("conductors");
        std::fs::create_dir_all(&config.share_dir).unwrap();
        std::fs::write(config.share_dir.join("index.html"), "conductor").unwrap();
        config.board = Some(BoardSettings {
            engine: None,
            port: 0,
        });
    })
    .await;
    let (lab, _ws, url) = link(lab).await;
    let (port, _) = parts(&url);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut page = String::new();
    stream.read_to_string(&mut page).await.unwrap();
    assert!(page.ends_with("conductor"), "{page}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_link_stays_when_the_page_that_made_it_leaves() {
    let (lab, ws, url) = shared().await;
    drop(ws);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let mut viewer = view(&url).await;
    assert_eq!(next(&mut viewer).await["type"], "snapshot");
    lab.end().await;
}
