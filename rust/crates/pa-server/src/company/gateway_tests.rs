//! TC-GATEWAY-01..03: a viewer's control of a run's PTY (`companyTerminalGateway.ts`).

use std::sync::{Arc, Mutex};

use super::*;
use crate::company::proc::{BoxFuture, Screen, TerminalControl};

const SESSION: &str = "0b9c7a52-5b35-4b52-9d1c-2f6a4c3a8e11";

/// A PTY that records what a viewer did to it.
#[derive(Default)]
pub struct FakeControl {
    pub calls: Mutex<Vec<String>>,
    pub screen: Mutex<String>,
}

impl TerminalControl for FakeControl {
    fn write(&self, key: &str, data: &str) -> BoxFuture<Result<(), Failure>> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("write {key} {data}"));
        Box::pin(async { Ok(()) })
    }

    fn resize(&self, key: &str, cols: u16, rows: u16) -> BoxFuture<Result<(), Failure>> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("resize {key} {cols}x{rows}"));
        Box::pin(async { Ok(()) })
    }

    fn snapshot(&self, key: &str) -> BoxFuture<Result<Screen, Failure>> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("snapshot {key}"));
        let data = self.screen.lock().expect("screen").clone();
        Box::pin(async move { Ok(Screen { data, seq: 7 }) })
    }
}

/// A folder whose run `SESSION:2` is live, its PTY a [`FakeControl`].
pub fn live_folder(name: &str) -> (Arc<Folder>, Arc<FakeControl>) {
    let root = std::env::temp_dir().join(format!("pa-gateway-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = root.join("work");
    std::fs::create_dir_all(&workspace).expect("workspace");
    let folder = Folder::open(&root.join("home"), &workspace.to_string_lossy()).expect("open");
    let control = Arc::new(FakeControl::default());
    *control.screen.lock().expect("screen") =
        base64::engine::general_purpose::STANDARD.encode("screen");
    folder.terminal.configure(
        Arc::clone(&control) as Arc<dyn TerminalControl>,
        Arc::new(|s: &str, e: f64| s == SESSION && (e - 2.0).abs() < 0.5),
    );
    (Arc::new(folder), control)
}

fn calls(control: &FakeControl) -> Vec<String> {
    control.calls.lock().expect("calls").clone()
}

/// TC-GATEWAY-01: an attach reads the screen and grants a lease; only that lease writes and
/// resizes; a later attach takes the session; a detach needs the current lease.
#[tokio::test]
async fn the_lease_holder_alone_controls_the_pty() {
    let (folder, control) = live_folder("lease");
    let gateway = &folder.terminal;
    let not_live = gateway
        .attach(&folder, SESSION, 1.0, (None, None), |_| {})
        .await
        .expect_err("epoch 1 is gone");
    assert_eq!(not_live.code, "terminal_session_not_live");
    assert_eq!(
        not_live.message.as_deref(),
        Some(
            format!("Session {SESSION} has no live run at epoch 1; its terminal is not available.")
                .as_str()
        )
    );
    let mut granted = String::new();
    let first = gateway
        .attach(&folder, SESSION, 2.0, (None, None), |l| {
            granted = l.to_owned();
        })
        .await
        .expect("attach");
    assert_eq!(granted, first.lease_id);
    assert_eq!((first.cols, first.rows, first.seq), (120.0, 32.0, 7));
    assert_eq!(
        first.data,
        base64::engine::general_purpose::STANDARD.encode("screen")
    );
    let key = format!("{SESSION}:2");
    assert_eq!(
        calls(&control),
        vec![format!("snapshot {key}")],
        "the default size is not resized"
    );
    assert_eq!(
        gateway
            .write(&folder, SESSION, 2.0, "ls", "other")
            .await
            .expect_err("stale")
            .code,
        "invalid_terminal_lease"
    );
    gateway
        .write(&folder, SESSION, 2.0, "ls", &first.lease_id)
        .await
        .expect("write");
    let big = "x".repeat(8 * 1024 + 1);
    assert_eq!(
        gateway
            .write(&folder, SESSION, 2.0, &big, &first.lease_id)
            .await
            .expect_err("big")
            .code,
        "terminal_input_too_large"
    );
    gateway
        .resize(&folder, SESSION, 2.0, (90, 20), &first.lease_id)
        .await
        .expect("resize");
    let second = gateway
        .attach(&folder, SESSION, 2.0, (Some(100.0), Some(30.0)), |_| {})
        .await
        .expect("second viewer");
    assert_eq!((second.cols, second.rows), (100.0, 30.0));
    assert_eq!(
        calls(&control)[1..],
        [
            format!("write {key} ls"),
            format!("resize {key} 90x20"),
            format!("resize {key} 100x30"),
            format!("snapshot {key}"),
        ]
    );
    assert_eq!(
        gateway
            .write(&folder, SESSION, 2.0, "x", &first.lease_id)
            .await
            .expect_err("taken")
            .code,
        "invalid_terminal_lease"
    );
    assert_eq!(
        gateway
            .detach(SESSION, 2.0, &first.lease_id)
            .expect_err("not its lease")
            .code,
        "invalid_terminal_lease"
    );
    assert!(gateway.has_viewer(SESSION, 2.0));
    gateway
        .detach(SESSION, 2.0, &second.lease_id)
        .expect("detach");
    assert!(!gateway.has_viewer(SESSION, 2.0));
    let gone = gateway
        .detach(SESSION, 2.0, &second.lease_id)
        .expect_err("gone");
    assert_eq!(gone.code, "terminal_not_attached");
    assert_eq!(
        gone.message.as_deref(),
        Some(format!("No terminal is attached for {SESSION}.").as_str())
    );
}

/// TC-GATEWAY-02: a long screen keeps its newest 64 KiB, from a line start.
#[test]
fn a_long_screen_keeps_its_newest_lines() {
    let engine = &base64::engine::general_purpose::STANDARD;
    let short = engine.encode("abc\n");
    assert_eq!(bound_framebuffer(&short), short);
    let mut screen = "old\n".repeat(20_000);
    screen.push_str("last line");
    let bounded = engine
        .decode(bound_framebuffer(&engine.encode(&screen)))
        .expect("base64");
    assert!(bounded.len() <= 64 * 1024);
    assert!(bounded.starts_with(b"old\n"));
    assert!(bounded.ends_with(b"last line"));
    let no_newline = "y".repeat(70_000);
    let cut = engine
        .decode(bound_framebuffer(&engine.encode(&no_newline)))
        .expect("base64");
    assert_eq!(cut.len(), 64 * 1024);
}
