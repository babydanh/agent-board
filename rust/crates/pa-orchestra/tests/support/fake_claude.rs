//! A stand-in for the claude command line: every user message on stdin is an instruction. It notes
//! its arguments in `argv.log` and every control response in `answers.log`, both in the working folder.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Its children are left on purpose: ending them is what the tests check.
#![allow(clippy::zombie_processes)]

use std::io::{BufRead, Write};
use std::time::Duration;

use serde_json::{Value, json};

#[expect(clippy::too_many_lines, reason = "one arm for each instruction")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--sleep"] {
        std::thread::sleep(Duration::from_secs(120));
        return;
    }
    if args == ["--version"] {
        println!("2.1.999 (Claude Code)");
        return;
    }
    // As omp: the content of a file is the answer to anything.
    if args.first().is_some_and(|a| a == "--answer-with") {
        note(&format!("{}.log", args[1]), &json!(args[2..]).to_string());
        println!("{}", std::fs::read_to_string(&args[1]).unwrap());
        return;
    }
    note("argv.log", &json!(args).to_string());
    let config = std::env::var("CLAUDE_CONFIG_DIR").unwrap_or_default();
    note("config.log", &json!(config).to_string());
    note("pid.log", &std::process::id().to_string());
    if args.windows(2).any(|pair| pair == ["--mode", "rpc-ui"]) {
        return omp(!args.iter().any(|a| a == "--no-gate"));
    }
    let after = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .map(|at| args[at + 1].clone())
    };
    let session = after("--session-id").or_else(|| after("--resume")).unwrap();
    let mut input = std::io::stdin().lock().lines();
    let mut answered = String::new();
    while let Some(Ok(line)) = input.next() {
        let message: Value = serde_json::from_str(&line).unwrap();
        if message["type"] == "control_response" {
            note("answers.log", &line);
            continue;
        }
        emit(&json!({ "type": "system", "subtype": "init", "session_id": session }));
        let text = message["message"]["content"].as_str().unwrap().to_owned();
        let (word, rest) = text.split_once(' ').unwrap_or((&text, ""));
        match word {
            // Like a worker, it answers the task and not the fields written under it.
            "ECHO" => {
                let task = rest.split("\n\nTiêu chí xong:").next().unwrap_or(rest);
                task.clone_into(&mut answered);
                say(task);
            }
            // One that checks is given criteria only: it reports them.
            "Soát," => {
                let criteria = rest
                    .lines()
                    .find_map(|line| line.strip_prefix("Tiêu chí: "));
                criteria.unwrap_or_default().clone_into(&mut answered);
                say(&answered);
            }
            // Its plan names a part that is open already: it means it so.
            "(App)" if rest.starts_with("Kế hoạch vừa rồi có phần trùng") => {
                note("twice.log", rest);
                say("Đã nhận");
            }
            // Longer at it than the page waits between two frames: "running" is seen.
            "(App)" if rest.contains("LÂU") => {
                std::thread::sleep(std::time::Duration::from_millis(500));
                say(&answered);
            }
            // A report sent back for its fields: the same words again.
            "(App)" => say(&answered),
            "REPLAY" => {
                for line in std::fs::read_to_string(rest).unwrap().lines() {
                    println!("{line}");
                    if line.contains("\"control_request\"") {
                        note("answers.log", &input.next().unwrap().unwrap());
                    }
                }
                continue;
            }
            "ASK" => {
                emit(
                    &json!({ "type": "control_request", "request_id": "r1", "request": { "subtype": "can_use_tool",
                    "tool_name": "Bash", "input": { "command": rest }, "tool_use_id": "u1" } }),
                );
                note("answers.log", &input.next().unwrap().unwrap());
            }
            "CHILD" => {
                let me = std::env::current_exe().unwrap();
                let child = std::process::Command::new(me)
                    .arg("--sleep")
                    .spawn()
                    .unwrap();
                say(&child.id().to_string());
                std::thread::sleep(Duration::from_secs(120));
            }
            "LEAVE" => {
                // Ends well while its child still runs.
                let me = std::env::current_exe().unwrap();
                let child = std::process::Command::new(me)
                    .arg("--sleep")
                    .spawn()
                    .unwrap();
                say(&child.id().to_string());
            }
            "LONG" => {
                let mut out = std::io::stdout().lock();
                let part = vec![b'x'; 1024 * 1024];
                for _ in 0..40 {
                    out.write_all(&part).unwrap();
                }
                out.write_all(b"\n").unwrap();
                drop(out);
                say("after");
            }
            "CRASH" => {
                eprintln!("boom");
                std::process::exit(3);
            }
            // Prints a plan of one part: "PLAN <to>|<task>".
            "PLAN" => {
                let (to, task) = rest.split_once('|').unwrap();
                let part = json!([{ "id": "1", "title": "Phần", "after": [], "to": to, "task": task,
                    "done": "xong việc", "check": "không" }]);
                say(&format!("```plan\n{part}\n```"));
            }
            _ => told(word),
        }
        emit(&json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" }));
    }
}

/// What the app tells a conductor of its own.
fn told(word: &str) {
    match word {
        // A press, and what came back.
        "Người" | "App" | "Thợ" | "Con" | "Các" | "(Bàn" => say("Đã nhận"),
        "/compact" => {}
        // Asked for its notes before a new session.
        "Ghi" => say(concat!(
            "```notes\n## Mục tiêu\nmật mã dự án là cú xanh\n## Ràng buộc\nkhông\n",
            "## Đã quyết\nkhông\n## Đã thử hỏng\nkhông\n## Việc dở\nkhông\n",
            "## Câu hỏi mở\nkhông\n```"
        )),
        _ => panic!("unknown instruction {word}"),
    }
}

/// As `omp --mode rpc-ui`, with the gate loaded or not.
fn omp(gate: bool) {
    let ready = json!({ "type": "extension_ui_request", "id": "n", "method": "notify", "message": "orchestra:ready" });
    if gate {
        emit(&ready);
    }
    let mut input = std::io::stdin().lock().lines();
    while let Some(Ok(line)) = input.next() {
        let command: Value = serde_json::from_str(&line).unwrap();
        if command["type"] == "get_state" {
            emit(
                &json!({ "type": "response", "command": "get_state", "data": { "sessionId": "omp-s1" } }),
            );
        }
        if command["type"] != "prompt" {
            continue;
        }
        let text = command["message"].as_str().unwrap();
        if let Some(wanted) = text.strip_prefix("ASK ") {
            let call =
                json!({ "tool": "bash", "id": "u1", "input": { "command": wanted } }).to_string();
            emit(
                &json!({ "type": "extension_ui_request", "id": "r1", "method": "confirm", "title": "orchestra:gate", "message": call }),
            );
            note("answers.log", &input.next().unwrap().unwrap());
        }
        emit(
            &json!({ "type": "message_end", "message": { "role": "assistant", "content": [{ "type": "text", "text": text }] } }),
        );
        emit(&json!({ "type": "agent_end" }));
    }
}

fn emit(value: &Value) {
    println!("{value}");
}

fn say(text: &str) {
    emit(
        &json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [{ "type": "text", "text": text }] } }),
    );
}

fn note(file: &str, line: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}
