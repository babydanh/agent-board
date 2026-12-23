//! F10 over a real socket: a recording becomes text. The transcription service is a fake on
//! loopback and the key a made-up one; the real service is never reached.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// The key comes from the environment; it is changed only while no other thread runs.
#![allow(unsafe_code)]

#[path = "support/orchestra.rs"]
mod support;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, until};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// Answers one request with `body` and hands over what was sent.
async fn fake_groq(body: &'static str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/audio", listener.local_addr().unwrap());
    let (sent, received) = mpsc::channel(1);
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut part = [0; 4096];
        // The form ends with its closing boundary.
        while !request.ends_with(b"--\r\n") {
            let n = stream.read(&mut part).await.unwrap();
            assert!(n > 0, "the request ended early");
            request.extend_from_slice(&part[..n]);
        }
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(reply.as_bytes()).await.unwrap();
        sent.send(String::from_utf8_lossy(&request).into_owned())
            .await
            .unwrap();
    });
    (url, received)
}

async fn lab(groq_url: String) -> (Lab, Ws) {
    let lab = Lab::with(|config| config.voice.groq_url = groq_url).await;
    let ws = lab.with_conductor().await;
    (lab, ws)
}

async fn request(ws: &mut Ws, id: &str, name: &str, params: Value) -> Value {
    ask(ws, id, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == id).await
}

/// Sends a recording and asks for its words.
async fn write(ws: &mut Ws, id: &str, mime: &str) -> Value {
    // "sound" as base64.
    let upload = json!({ "type": "upload", "uploadId": id, "data": "c291bmQ=" });
    ask(ws, "up", &upload).await;
    until(ws, |m| m["commandId"] == "up").await;
    let params = json!({ "upload": id, "mime": mime });
    request(ws, id, "voice.write", params).await
}

fn run(test: impl Future<Output = ()>) {
    tokio::runtime::Runtime::new().unwrap().block_on(test);
}

async fn without_a_key() {
    let (lab, mut ws) = lab("http://127.0.0.1:1/never".to_owned()).await;
    let state = request(&mut ws, "s", "voice.state", json!({})).await;
    assert_eq!(state["data"]["ready"], false, "{state}");
    assert!(
        state["data"]["note"]
            .as_str()
            .unwrap()
            .contains("GROQ_API_KEY")
    );
    let refused = write(&mut ws, "w", "audio/webm").await;
    assert_eq!(refused["type"], "refused", "{refused}");
    lab.end().await;
}

async fn with_a_key() {
    let (url, mut received) = fake_groq(r#"{"text":" xin chào "}"#).await;
    let (lab, mut ws) = lab(url).await;
    let state = request(&mut ws, "s", "voice.state", json!({})).await;
    assert_eq!(state["data"], json!({ "ready": true }), "{state}");
    assert!(!state.to_string().contains("gsk_"), "{state}");
    let bad = write(&mut ws, "b", "text/html").await;
    assert_eq!(bad["type"], "refused", "{bad}");
    let written = write(&mut ws, "w", "audio/webm;codecs=opus").await;
    assert_eq!(written["data"], json!({ "text": "xin chào" }), "{written}");
    let sent = received.recv().await.unwrap();
    assert!(sent.contains("\r\n\r\nsound\r\n"), "the recording was sent");
    lab.end().await;
}

#[test]
fn a_recording_becomes_text_only_with_a_key() {
    // SAFETY: no other thread of this process runs yet: the one test builds its runtimes below.
    unsafe { std::env::remove_var("GROQ_API_KEY") };
    run(without_a_key());
    // SAFETY: the runtime above is gone, with its threads.
    unsafe { std::env::set_var("GROQ_API_KEY", "gsk_madeUpForTheTest") };
    run(with_a_key());
}
