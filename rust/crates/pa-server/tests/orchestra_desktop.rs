//! F12 over a real socket: images kept for a message, and starting with the system through a stand-in.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use pa_server::orchestra::{Config, StartWithSystem, serve};
use serde_json::{Value, json};
use support::{Lab, Ws, ask, config, next, until};

/// Never the real one: that one writes to the registry.
#[derive(Debug, Default)]
struct Switch(AtomicBool);

impl StartWithSystem for Switch {
    fn is_on(&self) -> Result<bool, String> {
        Ok(self.0.load(Ordering::SeqCst))
    }

    fn turn(&self, on: bool) -> Result<(), String> {
        self.0.store(on, Ordering::SeqCst);
        Ok(())
    }
}

async fn request(ws: &mut Ws, kind: &str, params: Value) -> Result<Value, String> {
    ask(ws, kind, &json!({ "type": kind, "params": params })).await;
    let answer = until(ws, |m| m["commandId"] == kind).await;
    match answer["type"].as_str().unwrap() {
        "refused" => Err(answer["message"].as_str().unwrap().to_owned()),
        _ => Ok(answer["data"].clone()),
    }
}

async fn lab() -> (Lab, Ws) {
    let lab = Lab::new().await;
    let mut ws = lab.connect().await;
    next(&mut ws).await;
    (lab, ws)
}

/// Sends "image" as the upload `u`, then asks to keep it.
async fn save(ws: &mut Ws, mime: &str) -> Result<PathBuf, String> {
    let upload = json!({ "type": "upload", "uploadId": "u", "data": "aW1hZ2U=" });
    ask(ws, "up", &upload).await;
    until(ws, |m| m["commandId"] == "up").await;
    let params = json!({ "upload": "u", "mime": mime });
    let saved = request(ws, "desktop.saveImage", params).await?;
    Ok(saved["path"].as_str().unwrap().into())
}

fn age(file: &Path, days: u64) {
    let file = std::fs::File::options().write(true).open(file).unwrap();
    let then = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
    file.set_modified(then).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_image_is_kept_under_the_home_and_an_old_one_goes() {
    let (lab, mut ws) = lab().await;
    let first = save(&mut ws, "image/png").await.unwrap();
    let folder = lab
        .root
        .join("home")
        .join(".pixel-agents")
        .join("attachments");
    assert_eq!(first.parent(), Some(folder.as_path()));
    assert_eq!(first.extension().unwrap(), "png");
    assert_eq!(std::fs::read(&first).unwrap(), b"image");

    let other = folder.join("20251201000000-0a1b2c3d.png");
    std::fs::write(&other, "of the Board").unwrap();
    age(&first, 8);
    age(&other, 8);
    let second = save(&mut ws, "image/jpeg").await.unwrap();
    assert!(!first.exists() && second.exists() && other.exists());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_images_are_kept() {
    let (lab, mut ws) = lab().await;
    let refused = save(&mut ws, "image/svg+xml").await;
    assert_eq!(
        refused,
        Err("Chỉ nhận ảnh PNG, JPEG, GIF hoặc WebP".to_owned())
    );
    assert!(!lab.root.join("home/.pixel-agents/attachments").exists());
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_an_app_around_it_offers_no_start_with_the_system() {
    let (lab, mut ws) = lab().await;
    let state = request(&mut ws, "desktop.state", json!({})).await.unwrap();
    assert_eq!(state, json!({ "canPickFolder": cfg!(windows) }));
    let on = request(&mut ws, "desktop.startWithSystem", json!({ "on": true })).await;
    assert_eq!(on, Err("Máy này chưa làm được việc đó".to_owned()));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn starting_with_the_system_is_off_until_it_is_switched_on() {
    let mut lab = Lab::new().await;
    let switch = Arc::new(Switch::default());
    let other = lab.root.join("other");
    let around: Arc<dyn StartWithSystem> = switch.clone();
    let server = serve(Config {
        start_with_system: Some(around),
        ..config(&other)
    });
    std::mem::replace(&mut lab.server, server.await.unwrap())
        .shutdown()
        .await;
    let mut ws = lab.connect().await;
    next(&mut ws).await;
    let state = request(&mut ws, "desktop.state", json!({})).await.unwrap();
    assert_eq!(state["startsWithSystem"], false);
    for on in [true, false] {
        let turned = request(&mut ws, "desktop.startWithSystem", json!({ "on": on })).await;
        assert_eq!(turned, Ok(Value::Null));
        assert_eq!(switch.is_on(), Ok(on));
        let state = request(&mut ws, "desktop.state", json!({})).await.unwrap();
        assert_eq!(state["startsWithSystem"], on);
    }
    lab.end().await;
}
