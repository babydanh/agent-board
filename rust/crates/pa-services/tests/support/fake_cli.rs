//! Test helper for the runners' tests: a stand-in for the claude, agy and omp command lines.
//!
//! It reads a script (JSON) from stdin, or from the file named by an argument that starts with
//! `@` (the omp print-mode prompt file), and plays it: lines on stdout, text on stderr, an exit
//! code. A script may also echo its argv and its `--mcp-config` file, start a child that outlives
//! it (its own pid and the child's go to `pidFile` when named), or hold until it is killed. Run as `auth status` it answers by its own file name (a copy
//! named `...-in` is signed in, `...-out` is not) and notes each call in `<exe>.calls`. Never
//! installed; only the tests spawn it.

use std::io::{Read, Write};
use std::time::Duration;

use serde_json::{Value, json};

/// How long a held process, and the child it starts, stay alive without being killed.
const HOLD: Duration = Duration::from_secs(120);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|first| first == "--child") {
        std::thread::sleep(HOLD);
        return;
    }
    if args == ["auth", "status"] {
        auth_status();
        return;
    }
    let script = read_script(&args);
    let mut out = std::io::stdout();
    let pause = |key: &str| {
        let millis = script[key].as_u64().unwrap_or(0);
        if millis > 0 {
            std::thread::sleep(Duration::from_millis(millis));
        }
    };
    pause("sleepBeforeMs");
    if script["echoArgs"] == true {
        say(&mut out, &json!({ "argv": args }).to_string());
    }
    if script["echoMcpConfig"] == true {
        say(&mut out, &mcp_report(&args).to_string());
    }
    if script["spawnChild"] == true {
        let child = std::env::current_exe().ok().and_then(|exe| {
            std::process::Command::new(exe)
                .arg("--child")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()
        });
        let pid = child.map(|c| c.id());
        if let Some(path) = script["pidFile"].as_str() {
            let pids = json!({ "self": std::process::id(), "child": pid });
            let _ = std::fs::write(path, pids.to_string());
        }
        say(&mut out, &json!({ "childPid": pid }).to_string());
        let text = format!("child {}", pid.unwrap_or(0));
        let progress = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": text }] } });
        say(&mut out, &progress.to_string());
    }
    if script["echoResult"] == true {
        let report = json!({ "argv": args, "mcp": mcp_report(&args) });
        let result = json!({ "type": "result", "is_error": false, "result": report.to_string() });
        say(&mut out, &result.to_string());
    }
    for line in script["lines"].as_array().into_iter().flatten() {
        say(&mut out, line.as_str().unwrap_or_default());
    }
    if let Some(text) = script["stderr"].as_str() {
        let _ = std::io::stderr().write_all(text.as_bytes());
    }
    pause("sleepMs");
    if script["hold"] == true {
        std::thread::sleep(HOLD);
    }
    let code = script["exit"].as_i64().unwrap_or(0);
    std::process::exit(i32::try_from(code).unwrap_or(1));
}

fn say(out: &mut impl Write, line: &str) {
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// ¦claude auth status¦: the answer depends on the program's file name; every call is noted.
fn auth_status() {
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    let mut calls = exe.clone().into_os_string();
    calls.push(".calls");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(calls)
    {
        let _ = writeln!(file, "auth status");
    }
    if name.ends_with("-slow") {
        std::thread::sleep(Duration::from_millis(600));
    }
    if name.ends_with("-out") {
        println!("{}", json!({ "loggedIn": false, "authMethod": "none" }));
        std::process::exit(1);
    }
    println!(
        "{}",
        json!({ "loggedIn": true, "authMethod": "claude.ai", "email": "private@example.com" })
    );
}

/// The script: the file of an `@path` argument, else all of stdin; an unreadable one plays as empty.
fn read_script(args: &[String]) -> Value {
    let mut text = String::new();
    match args.iter().find_map(|arg| arg.strip_prefix('@')) {
        Some(path) => text = std::fs::read_to_string(path).unwrap_or_default(),
        None => {
            let _ = std::io::stdin().read_to_string(&mut text);
        }
    }
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

/// What the run's `--mcp-config` file looks like while the process runs.
fn mcp_report(args: &[String]) -> Value {
    let path = args
        .iter()
        .position(|arg| arg == "--mcp-config")
        .and_then(|at| args.get(at + 1));
    let Some(path) = path else {
        return json!({ "mcpConfig": null });
    };
    let content = std::fs::read_to_string(path).ok();
    json!({ "mcpConfig": { "path": path, "content": content, "mode": file_mode(path) } })
}

#[cfg(unix)]
fn file_mode(path: &str) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .ok()
        .map(|meta| meta.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn file_mode(_path: &str) -> Option<u32> {
    None
}
