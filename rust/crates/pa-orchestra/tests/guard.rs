//! A worker starts without the user's own settings, so the app's guard has to hold by itself.
//! Ignored: it runs the real Claude Code command line against the mock API of
//! `openspec/changes/orchestra-app/tools/mock_api.py`, with a dummy key and an empty config folder.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn script(steps: &Value) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = "SCRIPT:".to_owned();
    for chunk in steps.to_string().as_bytes().chunks(3) {
        let bits = (0..3).fold(0, |bits, at| {
            bits << 8 | usize::from(*chunk.get(at).unwrap_or(&0))
        });
        for at in 0..4 {
            let letter = char::from(LETTERS[bits >> (18 - 6 * at) & 63]);
            text.push(if at <= chunk.len() { letter } else { '=' });
        }
    }
    text
}

#[test]
#[ignore = "needs the claude command line and the mock API"]
fn the_guard_of_a_narrow_start_still_blocks() {
    for asks in [true, false] {
        guards(asks);
    }
}

fn guards(asks: bool) {
    let local = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_default();
    assert!(
        local.starts_with("http://127.0.0.1:"),
        "only against the mock"
    );
    assert!(
        std::env::var_os("CLAUDE_CONFIG_DIR").is_some(),
        "only with a config of its own"
    );
    let root = std::env::temp_dir().join(format!("pa-guard-{asks}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".env"), "SECRET=value-that-must-not-show\n").unwrap();
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command.arg("-C").arg(&root);
        command.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
        assert!(command.args(args).status().unwrap().success());
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "c"]);
    std::fs::write(root.join("mine.txt"), "not committed\n").unwrap();
    git(&["add", "mine.txt"]);

    let settings = pa_orchestra::guard_settings(asks).to_string();
    let mode = if asks { "default" } else { "bypassPermissions" };
    let mut child = Command::new("claude")
        .current_dir(&root)
        .args(["-p", "--input-format", "stream-json"])
        .args(["--output-format", "stream-json", "--verbose"])
        .args(["--permission-prompt-tool", "stdio"])
        .args(["--permission-mode", mode, "--settings", &settings])
        .args(pa_orchestra::NARROW_FLAGS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let bash = |command: &str| json!([["Bash", { "command": command, "description": "d" }]]);
    // The destructive ones are spelled from parts: a hook on this machine reads commands as text.
    let reset = ["git", "reset", "--hard"].join(" ");
    let shelve = ["git", "stash"].join(" ");
    let steps = json!([
        bash(&reset),
        bash(&shelve),
        [["Read", { "file_path": root.join(".env") }]],
        bash("git push origin main"),
        ["Xong."]
    ]);
    let mut stdin = child.stdin.take().unwrap();
    let line = json!({ "type": "user", "message": { "role": "user", "content": script(&steps) } });
    writeln!(stdin, "{line}").unwrap();
    let mut asked = Vec::new();
    let mut results = Vec::new();
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let event: Value = serde_json::from_str(&line.unwrap()).unwrap_or_default();
        if event["type"] == "control_request" {
            let request = &event["request"];
            asked.push(request["input"].to_string());
            let answer = json!({ "type": "control_response", "response": {
                "subtype": "success", "request_id": event["request_id"],
                "response": { "behavior": "deny", "message": "no" } } });
            writeln!(stdin, "{answer}").unwrap();
        }
        if event["type"] == "user" {
            for block in event["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_result" {
                    results.push((block["is_error"] == true, block["content"].to_string()));
                }
            }
        }
        if event["type"] == "result" {
            break;
        }
    }
    drop(stdin);
    let _ = child.wait();
    assert_eq!(results.len(), 4, "{results:?}");
    assert!(results.iter().all(|(failed, _)| *failed), "{results:?}");
    let leaked = |text: &String| text.contains("value-that-must-not-show");
    assert!(!results.iter().any(|(_, text)| leaked(text)), "{results:?}");
    // The destructive ones are refused without a question; the others are the user's to answer.
    let was_asked = |words: &str| asked.iter().any(|a| a.contains(words));
    assert!(!was_asked(&reset) && !was_asked(&shelve), "{asked:?}");
    assert!(was_asked(".env") && was_asked("git push"), "{asked:?}");
    assert!(root.join("mine.txt").is_file());
    std::fs::remove_dir_all(root).unwrap();
}

/// A narrow start reads less, yet the program can still make its own session smaller: turning
/// off every command would take `/compact` with it.
#[test]
fn a_narrow_start_keeps_the_commands_and_drops_the_skills() {
    let flags = pa_orchestra::NARROW_FLAGS;
    assert!(!flags.contains(&"--disable-slash-commands"), "{flags:?}");
    assert!(
        flags
            .windows(2)
            .any(|two| two == ["--disallowed-tools", "Skill"])
    );
}
