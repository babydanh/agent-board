//! TC-MOVE-03: the shell left behind by a program that was ended does not print the mouse.
#![cfg(windows)]
#![allow(clippy::expect_used)]

use std::io::Write;
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pa_os::pty::PtyHost;
use pa_os::terminal;
use serde_json::{Value, json};
use windows_sys::Win32::System::Console::FreeConsole;

struct Lines(Sender<String>);

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.send(String::from_utf8_lossy(bytes).into_owned());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Adds what the terminal shows to `seen` until `done`.
fn read(
    frames: &Receiver<String>,
    raw: &mut String,
    seen: &mut String,
    done: impl Fn(&str) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(seen) {
        let left = end.saturating_duration_since(Instant::now());
        let frame = frames.recv_timeout(left);
        raw.push_str(&frame.unwrap_or_else(|_| panic!("not seen in {seen:?}")));
        while let Some((line, rest)) = raw.split_once('\n') {
            let frame: Value = serde_json::from_str(line).unwrap_or_default();
            let data = frame["data"].as_str().unwrap_or_default();
            let bytes = STANDARD.decode(data).unwrap_or_default();
            seen.push_str(&String::from_utf8_lossy(&bytes));
            *raw = rest.to_owned();
        }
    }
}

fn pid_in(seen: &str) -> Option<u32> {
    let (_, rest) = seen.rsplit_once("pid=")?;
    rest.split_once(';')?.0.parse().ok()
}

#[test]
#[expect(
    unsafe_code,
    reason = "the app has no console, so neither may this test"
)]
fn the_terminal_of_an_ended_program_is_put_right() {
    // SAFETY: takes nothing.
    unsafe { FreeConsole() };
    let (send, frames) = channel();
    let host = PtyHost::new(Box::new(Lines(send)));
    let program =
        "$e=[char]27; [Console]::Write(\"$e[?1003h$e[?1006h$e[?2004hpid=$PID;\"); Start-Sleep 60";
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let shell = json!({ "id": "1", "op": "spawn", "sessionId": "s", "spec": {
        "file": "cmd.exe",
        "args": ["/d", "/k", "powershell", "-NoProfile", "-Command", program],
        "cwd": std::env::temp_dir(), "env": env, "cols": 120, "rows": 24, "term": "xterm-256color",
    }});
    let _ = host.handle_line(&shell.to_string());
    let (mut raw, mut seen) = (String::new(), String::new());
    read(&frames, &mut raw, &mut seen, |seen| pid_in(seen).is_some());
    let pid = pid_in(&seen).expect("the program");
    let left = terminal::of(pid).expect("its terminal");
    let ended = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output();
    assert!(ended.expect("taskkill runs").status.success());
    read(&frames, &mut raw, &mut seen, |seen| {
        seen.ends_with('>') || seen.contains(">\x1b")
    });
    assert!(!seen.contains("?2004l"), "{seen:?}");
    assert!(left.restore("Đã chuyển"));
    // The console of Windows keeps the mouse modes to itself; paste goes the same way and shows.
    read(&frames, &mut raw, &mut seen, |seen| {
        seen.contains("?2004l") && seen.contains("Đã chuyển")
    });
    host.dispose();
}
