//! The runners service end to end over a real pa-rpc connection, with `pa-fake-cli` standing in for
//! claude, agy and omp (task 3.3, TC-RUNNERS-*).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs};
use pa_rpc::{Endpoint, Registry, RpcClient, RpcError, RpcServer, Secret};
use pa_services::runners::{NAME, Runners, RunnersSettings};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);
const SIGNED_IN_ANSWER: &str = "signed_in";

struct Rig {
    _server: RpcServer,
    client: RpcClient,
    runners: Arc<Runners>,
    dir: PathBuf,
}

fn fake_cli() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pa-fake-cli"))
}

/// `pa-fake-cli` under the name `stem` (it plays the part its name says). A hard link, never a
/// copy: a copy is open for writing while it is written, and a child another test forks in that
/// moment keeps the write fd until it execs, so spawning the copy can fail with `ETXTBSY` on Linux
/// (the auth probe then reads `unknown`). The link sits in `CARGO_TARGET_TMPDIR`, on the binary's
/// own file system.
fn named_fake(stem: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pa-runners-{stem}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX));
    std::fs::hard_link(fake_cli(), &program).unwrap();
    program
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pa-runners-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn settings(dir: &Path) -> RunnersSettings {
    RunnersSettings {
        claude: fake_cli().into_os_string(),
        agy: fake_cli().into_os_string(),
        run_timeout: Duration::from_secs(60),
        result_max_chars: 4000,
        claude_config: None,
        config_poll: Duration::from_millis(50),
        temp_dir: dir.to_path_buf(),
    }
}

/// A server with the runners service and a Node client of `generation`.
async fn boot(name: &str, generation: u64, tune: impl FnOnce(&mut RunnersSettings)) -> Rig {
    let dir = scratch(name);
    let mut config = settings(&dir);
    tune(&mut config);
    let registry = Registry::new();
    let runners = Arc::new(Runners::new(registry.hub(), config));
    let registry = registry.with(NAME, runners.clone());
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let client = RpcClient::connect_as(&endpoint, secret, Registry::new(), generation)
        .await
        .unwrap();
    Rig {
        _server: server,
        client,
        runners,
        dir,
    }
}

impl Rig {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.client
            .call(&format!("runners.{method}"), params, WAIT)
            .await
    }

    async fn start_claude(&self, id: &str, script: &Value, mcp_config: &str) {
        let params = json!({
            "runId": id, "cwd": self.dir.to_string_lossy(), "prompt": script.to_string(), "mode": "edit",
            "permission": "acceptEdits", "allowedTools": ["Bash(npm test)"], "sessionId": "session-1", "resume": false,
            "maxTurns": "5", "maxBudgetUsd": "1.5", "mcpConfig": mcp_config,
        });
        assert_eq!(self.call("claudeStart", params).await, Ok(json!({})));
    }

    async fn start_agy(&self, id: &str, script: &Value) {
        let params =
            json!({ "runId": id, "cwd": self.dir.to_string_lossy(), "prompt": script.to_string() });
        assert_eq!(self.call("agyStart", params).await, Ok(json!({})));
    }

    /// Every view of `method` for `id` until the run ends; the last one is the final view.
    async fn views_until_end(&mut self, method: &str, id: &str) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let note = tokio::time::timeout(WAIT, self.client.next_notification())
                .await
                .expect("a notification before the deadline")
                .expect("the connection stays open");
            if note.method == method && note.params["runId"] == id {
                let running = note.params["state"] == "running";
                seen.push(note.params);
                if !running {
                    return seen;
                }
            }
        }
    }

    /// Reads views until one carries the progress text `child <pid>`; the pid.
    async fn child_pid(&mut self, method: &str, id: &str) -> u32 {
        loop {
            let note = tokio::time::timeout(WAIT, self.client.next_notification())
                .await
                .expect("a notification before the deadline")
                .expect("open");
            let pid = note.params["progress"]
                .as_str()
                .and_then(|text| text.strip_prefix("child "));
            if let (true, Some(pid)) = (note.method == method && note.params["runId"] == id, pid) {
                return pid.parse().unwrap();
            }
        }
    }
}

fn alive(pid: u32) -> bool {
    !matches!(NativeOs.probe(pid), ProbeResult::Absent)
}

async fn gone_within(pid: u32, wait: Duration) -> bool {
    let end = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < end {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn assistant(text: &str) -> String {
    json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": text }] } })
        .to_string()
}

fn result_line(text: &str) -> String {
    json!({ "type": "result", "is_error": false, "subtype": "success", "result": text }).to_string()
}

fn leftover_mcp_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("pixel-agents-claude-mcp-")
        })
        .count()
}

#[tokio::test]
async fn a_claude_run_should_finish_with_its_result_and_a_pid_in_the_first_view() {
    let mut rig = boot("finish", 1, |_| ()).await;
    let script = json!({ "lines": [assistant("Đang làm"), result_line("Xong việc")] });
    rig.start_claude("run-1", &script, r#"{"mcpServers":{}}"#)
        .await;
    let views = rig.views_until_end("runners.claudeView", "run-1").await;
    let last = views.last().unwrap();
    assert_eq!(
        (last["state"].as_str(), last["result"].as_str()),
        (Some("finished"), Some("Xong việc"))
    );
    assert!(
        views[0]["pid"].as_u64().is_some(),
        "the first view carries the pid: {:?}",
        views[0]
    );
    assert_eq!(last["sessionId"], "session-1");
}

#[tokio::test]
async fn the_mcp_config_should_be_a_private_file_never_in_argv_and_gone_after_the_run() {
    let mut rig = boot("mcpfile", 1, |_| ()).await;
    let mcp = r#"{"mcpServers":{"docs":{"command":"x","env":{"TOKEN":"SECRETVALUE"}}}}"#;
    rig.start_claude("run-1", &json!({ "echoResult": true }), mcp)
        .await;
    let views = rig.views_until_end("runners.claudeView", "run-1").await;
    let echoed: Value =
        serde_json::from_str(views.last().unwrap()["result"].as_str().unwrap()).unwrap();
    let argv: Vec<&str> = echoed["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        !argv.iter().any(|arg| arg.contains("SECRETVALUE")),
        "the config leaked into argv: {argv:?}"
    );
    let at = argv
        .iter()
        .position(|arg| *arg == "--mcp-config")
        .expect("--mcp-config in argv");
    assert!(argv[at + 1].contains("pixel-agents-claude-mcp-run-1-"));
    assert_eq!(echoed["mcp"]["mcpConfig"]["content"], mcp);
    #[cfg(unix)]
    assert_eq!(echoed["mcp"]["mcpConfig"]["mode"], 0o600);
    assert_eq!(
        leftover_mcp_files(&rig.dir),
        0,
        "the config file outlived the run"
    );
}

#[tokio::test]
async fn the_run_argv_should_be_the_one_node_builds() {
    let mut rig = boot("argv", 1, |_| ()).await;
    rig.start_claude("run-1", &json!({ "echoResult": true }), "{}")
        .await;
    let views = rig.views_until_end("runners.claudeView", "run-1").await;
    let echoed: Value =
        serde_json::from_str(views.last().unwrap()["result"].as_str().unwrap()).unwrap();
    let argv: Vec<String> = echoed["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        &argv[..4],
        ["-p", "--output-format", "stream-json", "--verbose"]
    );
    assert_eq!(argv[argv.len() - 2..], ["--session-id", "session-1"]);
    assert!(
        argv.windows(2)
            .any(|pair| pair == ["--allowedTools", "Bash(npm test)"])
    );
    assert!(
        argv.windows(2)
            .any(|pair| pair == ["--max-budget-usd", "1.5"])
    );
}

#[tokio::test]
async fn a_run_past_its_time_limit_should_end_as_timeout_and_lose_its_process_tree() {
    let mut rig = boot("timeout", 1, |s| {
        s.run_timeout = Duration::from_millis(1500);
    })
    .await;
    rig.start_claude("run-1", &json!({ "spawnChild": true, "hold": true }), "{}")
        .await;
    let child = rig.child_pid("runners.claudeView", "run-1").await;
    let views = rig.views_until_end("runners.claudeView", "run-1").await;
    let last = views.last().unwrap();
    assert_eq!(last["state"], "timeout");
    assert_eq!(last["error"], "Claude Code chạy quá lâu và đã bị dừng.");
    assert!(
        gone_within(child, Duration::from_secs(10)).await,
        "the child outlived the timeout"
    );
}

#[tokio::test]
async fn kill_should_end_the_run_as_killed_and_stop_its_process_tree() {
    let mut rig = boot("kill", 1, |_| ()).await;
    rig.start_claude("run-1", &json!({ "spawnChild": true, "hold": true }), "{}")
        .await;
    let child = rig.child_pid("runners.claudeView", "run-1").await;
    assert_eq!(
        rig.call("claudeKill", json!({ "runId": "run-1" })).await,
        Ok(Value::Null)
    );
    let views = rig.views_until_end("runners.claudeView", "run-1").await;
    assert_eq!(views.last().unwrap()["state"], "killed");
    assert!(
        gone_within(child, Duration::from_secs(10)).await,
        "the child outlived the kill"
    );
    assert_eq!(leftover_mcp_files(&rig.dir), 0);
}

#[tokio::test]
async fn forget_of_a_running_run_should_kill_it_first_and_drop_the_record() {
    let mut rig = boot("forget", 1, |_| ()).await;
    rig.start_claude("run-1", &json!({ "spawnChild": true, "hold": true }), "{}")
        .await;
    let child = rig.child_pid("runners.claudeView", "run-1").await;
    assert_eq!(
        rig.call("claudeForget", json!({ "runId": "run-1" })).await,
        Ok(Value::Null)
    );
    assert!(
        gone_within(child, Duration::from_secs(10)).await,
        "forget left the process running"
    );
    assert_eq!(
        rig.call("views", Value::Null).await,
        Ok(json!({ "claude": [], "agy": [] }))
    );
}

#[tokio::test]
async fn a_missing_program_should_fail_the_run_with_the_install_hint() {
    let mut rig = boot("missing", 1, |s| s.claude = "pa-no-such-claude".into()).await;
    rig.start_claude("run-1", &json!({}), "{}").await;
    let views = rig.views_until_end("runners.claudeView", "run-1").await;
    let last = views.last().unwrap();
    assert_eq!(last["state"], "failed");
    assert_eq!(
        last["error"],
        "Không tìm thấy lệnh claude. Cài Claude Code rồi chạy lại."
    );
    assert_eq!(leftover_mcp_files(&rig.dir), 0);
}

#[tokio::test]
async fn an_exit_without_a_result_should_fail_with_the_code_and_stderr() {
    let mut rig = boot("exit", 1, |_| ()).await;
    rig.start_claude("run-1", &json!({ "stderr": "boom", "exit": 3 }), "{}")
        .await;
    let views = rig.views_until_end("runners.claudeView", "run-1").await;
    assert_eq!(
        views.last().unwrap()["error"],
        "Claude Code thoát với mã 3: boom"
    );
}

#[tokio::test]
async fn an_agy_run_should_finish_with_the_response_and_its_conversation() {
    let mut rig = boot("agy", 1, |_| ()).await;
    let lines = [
        json!({ "event": "init", "conversation_id": "conv-9" }).to_string(),
        json!({ "event": "result", "result": { "status": "SUCCESS", "response": " Xong " } })
            .to_string(),
    ];
    rig.start_agy("run-1", &json!({ "lines": lines })).await;
    let views = rig.views_until_end("runners.agyView", "run-1").await;
    let last = views.last().unwrap();
    assert_eq!(
        (
            last["state"].as_str(),
            last["result"].as_str(),
            last["conversationId"].as_str()
        ),
        (Some("finished"), Some("Xong"), Some("conv-9"))
    );
    assert!(views[0]["pid"].as_u64().is_some());
}

#[tokio::test]
async fn ending_a_node_generation_should_stop_its_runs_and_leave_other_generations_alone() {
    let mut rig = boot("generation", 7, |_| ()).await;
    rig.start_claude("run-1", &json!({ "spawnChild": true, "hold": true }), "{}")
        .await;
    let child = rig.child_pid("runners.claudeView", "run-1").await;
    rig.runners.close_generation(8);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(alive(child), "another generation's close stopped this run");
    rig.runners.close_generation(7);
    assert!(
        gone_within(child, Duration::from_secs(10)).await,
        "the generation's close left the run running"
    );
}

#[tokio::test]
async fn a_run_id_used_twice_should_be_refused() {
    let rig = boot("twice", 1, |_| ()).await;
    rig.start_claude("run-1", &json!({ "hold": true }), "{}")
        .await;
    let params = json!({ "runId": "run-1", "cwd": ".", "prompt": "{}", "mode": "read", "permission": "plan", "allowedTools": [], "sessionId": "s", "resume": false, "maxTurns": "1", "maxBudgetUsd": "1", "mcpConfig": "{}" });
    assert!(matches!(
        rig.call("claudeStart", params).await,
        Err(RpcError::InvalidParams(_))
    ));
    rig.runners.close_generation(1);
}

fn claude_turn(id: &str, script: &Value) -> Value {
    json!({ "id": id, "kind": "claude", "cwd": ".", "prompt": script.to_string(), "label": "Đội trưởng", "model": "sonnet", "schema": "{}" })
}

#[tokio::test]
async fn a_claude_turn_should_answer_the_structured_output_as_compact_json() {
    let rig = boot("turn", 1, |_| ()).await;
    // Written by hand: a JSON value would sort the keys, and the order is what is checked.
    let result = r#"{"type":"result","is_error":false,"result":"","structured_output":{ "b": 1, "a": [1, 2] }}"#;
    let answer = rig
        .call("turn", claude_turn("t-1", &json!({ "lines": [result] })))
        .await;
    assert_eq!(answer, Ok(json!({ "text": r#"{"b":1,"a":[1,2]}"# })));
}

#[tokio::test]
async fn a_failed_turn_should_come_back_as_a_squad_leader_error() {
    let rig = boot("turnerr", 1, |_| ()).await;
    let error = rig
        .call(
            "turn",
            claude_turn("t-1", &json!({ "stderr": "mạng lỗi", "exit": 2 })),
        )
        .await
        .unwrap_err();
    assert_eq!(
        error,
        RpcError::service(
            "SquadLeaderError",
            None,
            "Đội trưởng gặp lỗi (mã thoát 2): mạng lỗi. Thử lại."
        )
    );
}

#[tokio::test]
async fn a_turn_past_its_time_limit_should_say_so() {
    let rig = boot("turntimeout", 1, |_| ()).await;
    let mut turn = claude_turn("t-1", &json!({ "hold": true }));
    turn["timeoutMs"] = json!(500);
    let error = rig.call("turn", turn).await.unwrap_err();
    assert_eq!(
        error,
        RpcError::service(
            "SquadLeaderError",
            None,
            "Claude Code quá 4 phút chưa trả lời. Thử lại."
        )
    );
}

#[tokio::test]
async fn cancel_should_reject_the_turn_as_stopped_and_kill_its_process() {
    let rig = boot("cancel", 1, |_| ()).await;
    let turn = claude_turn("t-1", &json!({ "spawnChild": true, "hold": true }));
    let (answer, cancelled) = tokio::join!(rig.call("turn", turn), async {
        // The turn keeps the fake's stdout, so the answer itself proves the process was stopped.
        tokio::time::sleep(Duration::from_millis(800)).await;
        rig.call("cancel", json!({ "id": "t-1" })).await
    });
    assert_eq!(cancelled, Ok(Value::Null));
    assert_eq!(
        answer.unwrap_err(),
        RpcError::service("SquadLeaderError", None, "Đội trưởng đã dừng.")
    );
}

#[tokio::test]
async fn an_omp_turn_should_read_the_prompt_from_a_private_file_report_live_and_clean_up() {
    let mut rig = boot("omp", 1, |_| ()).await;
    let update = json!({ "type": "message_update", "assistantMessageEvent": { "type": "text_delta", "delta": "Kế hoạch" } }).to_string();
    let end = json!({ "type": "agent_end", "messages": [{ "role": "assistant", "content": [{ "type": "text", "text": "Kế hoạch xong" }] }] }).to_string();
    let script = json!({ "lines": [update, end] });
    let turn = json!({
        "id": "t-1", "kind": "omp", "cwd": rig.dir.to_string_lossy(), "prompt": script.to_string(), "live": true,
        "command": { "file": fake_cli().to_string_lossy(), "args": [] }, "model": "p/m", "thinking": "high",
    });
    assert_eq!(
        rig.call("turn", turn).await,
        Ok(json!({ "text": "Kế hoạch xong" }))
    );
    let mut lives = Vec::new();
    while let Some(note) = rig.client.try_next_notification() {
        if note.method == "runners.turnLive" {
            lives.push(note.params);
        }
    }
    assert_eq!(
        lives,
        vec![
            json!({ "id": "t-1", "live": { "phase": "writing", "chars": 8, "text": "Kế hoạch" } })
        ]
    );
    let left: Vec<_> = std::fs::read_dir(&rig.dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("squad-leader-")
        })
        .collect();
    assert!(left.is_empty(), "the prompt directory outlived the turn");
}

#[tokio::test]
async fn the_auth_probe_should_read_signed_in_cache_it_and_forget_it_for_a_new_generation() {
    let program = named_fake("claude-in");
    let rig = boot("auth", 1, |s| {
        s.claude = program.clone().into_os_string();
    })
    .await;
    let first = rig
        .call("claudeAuthCheck", json!({ "force": false }))
        .await
        .unwrap();
    assert_eq!(first["state"], SIGNED_IN_ANSWER);
    assert!(first["checkedAt"].as_str().unwrap().ends_with('Z'));
    rig.call("claudeAuthCheck", json!({})).await.unwrap();
    let calls = |program: &Path| {
        std::fs::read_to_string(format!("{}.calls", program.display()))
            .unwrap_or_default()
            .lines()
            .count()
    };
    assert_eq!(calls(&program), 1, "a fresh answer should be reused");
    rig.call("claudeAuthCheck", json!({ "force": true }))
        .await
        .unwrap();
    assert_eq!(calls(&program), 2, "force asks again");
}

#[tokio::test]
async fn concurrent_auth_checks_should_share_one_probe() {
    let program = named_fake("claude-slow");
    let rig = boot("authslow", 1, |s| {
        s.claude = program.clone().into_os_string();
    })
    .await;
    let (a, b) = tokio::join!(
        rig.call("claudeAuthCheck", json!({ "force": true })),
        rig.call("claudeAuthCheck", json!({ "force": true }))
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a, b);
    assert_eq!(a["state"], SIGNED_IN_ANSWER);
    let calls = std::fs::read_to_string(format!("{}.calls", program.display()))
        .unwrap_or_default()
        .lines()
        .count();
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn a_missing_claude_should_read_as_missing_and_a_signed_out_one_as_signed_out() {
    let rig = boot("authmissing", 1, |s| s.claude = "pa-no-such-claude".into()).await;
    assert_eq!(
        rig.call("claudeAuthCheck", json!({})).await.unwrap()["state"],
        "missing"
    );
    let program = named_fake("claude-out");
    let rig = boot("authout", 1, |s| {
        s.claude = program.clone().into_os_string();
    })
    .await;
    assert_eq!(
        rig.call("claudeAuthCheck", json!({})).await.unwrap()["state"],
        "signed_out"
    );
}

#[tokio::test]
async fn the_mcp_replica_should_carry_only_the_sanitized_config_and_follow_the_file() {
    let dir = scratch("mcp-config");
    let config = dir.join(".claude.json");
    std::fs::write(&config, r#"{"mcpServers":{"docs":{"command":"npx","args":["-y","docs"]},"secret":{"url":"https://h/x?key=abc"}}}"#).unwrap();
    let mut rig = boot("mcp", 1, |s| s.claude_config = Some(config.clone())).await;
    let snapshot = rig.call("$replica", Value::Null).await.unwrap();
    let text = snapshot["state"]["mcpConfig"]
        .as_str()
        .expect("the config as text")
        .to_owned();
    assert_eq!(
        text,
        r#"{"mcpServers":{"docs":{"command":"npx","args":["-y","docs"]},"secret":null},"projects":{}}"#
    );
    assert!(!text.contains("abc"), "a credential crossed the pipe");
    std::fs::write(&config, r#"{"mcpServers":{"only":{"command":"x"}}}"#).unwrap();
    let update = loop {
        let note = tokio::time::timeout(WAIT, rig.client.next_notification())
            .await
            .unwrap()
            .unwrap();
        // The first read's own publish may still be queued ahead of the edit's.
        if note.method == "runners.$replica"
            && note.params["state"]["mcpConfig"]
                .as_str()
                .is_some_and(|text| text.contains("only"))
        {
            break note.params;
        }
    };
    assert_eq!(
        update["state"]["mcpConfig"],
        r#"{"mcpServers":{"only":{"command":"x"}},"projects":{}}"#
    );
}

#[tokio::test]
async fn an_unknown_method_should_not_be_found() {
    let rig = boot("unknown", 1, |_| ()).await;
    assert!(matches!(
        rig.call("nope", Value::Null).await,
        Err(RpcError::MethodNotFound(_))
    ));
}

fn read_pids(path: &Path) -> Option<(u32, u32)> {
    let pids: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let pid = |key: &str| pids[key].as_u64().and_then(|pid| u32::try_from(pid).ok());
    Some((pid("self")?, pid("child")?))
}

fn prompt_dirs(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("squad-leader-")
        })
        .count()
}

#[tokio::test]
async fn a_turn_whose_peer_left_should_still_be_stopped_and_cleaned_up_by_the_generation_close() {
    let Rig {
        _server,
        client,
        runners,
        dir,
    } = boot("turnpeer", 1, |_| ()).await;
    let pid_file = dir.join("pids.json");
    let script = json!({ "spawnChild": true, "hold": true, "pidFile": pid_file.to_string_lossy() });
    let turn = json!({
        "id": "t-1", "kind": "omp", "cwd": dir.to_string_lossy(), "prompt": script.to_string(),
        "command": { "file": fake_cli().to_string_lossy(), "args": [] }, "model": "p/m",
    });
    let (root, child) = {
        let call = client.call("runners.turn", turn, WAIT);
        tokio::pin!(call);
        loop {
            tokio::select! {
                answer = &mut call => panic!("the turn ended early: {answer:?}"),
                () = tokio::time::sleep(Duration::from_millis(50)) => {
                    if let Some(pids) = read_pids(&pid_file) {
                        break pids;
                    }
                }
            }
        }
    };
    // Node's pipe goes; the host closes that Node's generation once its process has ended.
    drop(client);
    tokio::time::sleep(Duration::from_millis(300)).await;
    runners.close_generation(1);
    let (root_gone, child_gone) = (
        gone_within(root, Duration::from_secs(10)).await,
        gone_within(child, Duration::from_secs(10)).await,
    );
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while prompt_dirs(&dir) > 0 && tokio::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        (root_gone, child_gone, prompt_dirs(&dir)),
        (true, true, 0),
        "(omp gone, its child gone, prompt directories left)"
    );
}

#[tokio::test]
async fn a_closed_generation_should_start_no_run_and_no_turn() {
    let rig = boot("closedgen", 1, |_| ()).await;
    rig.runners.close_generation(1);
    let claude = json!({ "runId": "run-1", "cwd": rig.dir.to_string_lossy(), "prompt": "{}", "mode": "read", "permission": "plan", "allowedTools": [], "sessionId": "s", "resume": false, "maxTurns": "1", "maxBudgetUsd": "1", "mcpConfig": "{}" });
    let agy = json!({ "runId": "run-2", "cwd": rig.dir.to_string_lossy(), "prompt": "{}" });
    let answers = (
        rig.call("claudeStart", claude).await,
        rig.call("agyStart", agy).await,
        rig.call("turn", claude_turn("t-1", &json!({}))).await,
    );
    assert_eq!(
        answers,
        (
            Err(RpcError::NotConnected),
            Err(RpcError::NotConnected),
            Err(RpcError::NotConnected)
        )
    );
}

#[tokio::test]
async fn a_peer_without_a_generation_should_start_no_run() {
    let dir = scratch("nogen");
    let registry = Registry::new();
    let runners = Arc::new(Runners::new(registry.hub(), settings(&dir)));
    let registry = registry.with(NAME, runners);
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let _server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let client = RpcClient::connect(&endpoint, secret, Registry::new())
        .await
        .unwrap();
    let agy = json!({ "runId": "run-1", "cwd": dir.to_string_lossy(), "prompt": "{}" });
    assert_eq!(
        client.call("runners.agyStart", agy, WAIT).await,
        Err(RpcError::NotConnected)
    );
}
