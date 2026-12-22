//! Host behaviour against a fake Node board (task 1.3, TC-HOST-01..03).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

const WAIT: Duration = Duration::from_secs(15);

/// Stands in for dist/cli.js: records each start, prints the ready line, then
/// idles, or exits with `FAKE_EXIT` before getting ready.
const FAKE_BOARD: &str = r"
const fs = require('fs');
const path = require('path');
const dir = process.env.FAKE_DIR;
const n = fs.readdirSync(dir).filter((f) => f.startsWith('start-')).length;
const rpcEnv = Object.keys(process.env).filter((k) => k.startsWith('PIXEL_AGENTS_RPC')).sort();
const inheritedSecret = process.env.PIXEL_AGENTS_RPC_SECRET === 'inherited';
const generation = process.env.PIXEL_AGENTS_RPC_GENERATION;
const hostPid = process.env.PIXEL_AGENTS_RPC_HOST_PID;
fs.writeFileSync(path.join(dir, 'start-' + n + '.json'), JSON.stringify({ pid: process.pid, argv: process.argv.slice(2), rpcEnv, inheritedSecret, generation, hostPid }));
if (process.env.FAKE_EXIT) process.exit(Number(process.env.FAKE_EXIT));
if (process.env.FAKE_EXIT_AT === String(n)) {
  console.error('rust_service_not_ported: workItems');
  process.exit(78);
}
console.log('\n  Pixel Agents server running at http://127.0.0.1:1/?token=SECRET123\n');
setInterval(() => {}, 1000);
";

struct Fixture {
    dir: PathBuf,
    host: Child,
}

impl Fixture {
    fn start(args: &[&str], extra_env: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pa-host-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake-cli.js");
        std::fs::write(&script, FAKE_BOARD).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_pixel-agents"));
        command
            .args(args)
            .env("PIXEL_AGENTS_CLI_JS", &script)
            .env("PIXEL_AGENTS_BOARD_LOG", dir.join("board.log"))
            .env("FAKE_DIR", &dir)
            .env_remove("PIXEL_AGENTS_RUST_SERVICES")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (key, value) in extra_env {
            command.env(key, value);
        }
        let host = command.spawn().unwrap();
        Self { dir, host }
    }

    /// The record of the n-th start of the fake board, waiting for it.
    fn start_record(&self, n: usize) -> Value {
        let path = self.dir.join(format!("start-{n}.json"));
        wait_until(|| {
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
        })
    }

    fn wait_exit(&mut self) -> ExitStatus {
        wait_until(|| self.host.try_wait().unwrap())
    }

    /// Waits until board.log holds `count` ready lines: the host restarts a
    /// child only after it got ready, so killing one earlier ends the host.
    fn wait_ready(&self, count: usize) {
        let log = self.dir.join("board.log");
        wait_until(|| {
            std::fs::read_to_string(&log)
                .ok()
                .filter(|text| text.matches("server running at").count() >= count)
        });
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.host.kill();
        let _ = self.host.wait();
        // Without a Job Object (unix) the fake boards outlive the killed host.
        #[cfg(unix)]
        for n in 0.. {
            let Ok(text) = std::fs::read_to_string(self.dir.join(format!("start-{n}.json"))) else {
                break;
            };
            if let Some(pid) = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|r| r["pid"].as_u64())
            {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait_until<T>(mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "condition not met within {WAIT:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn pid_of(record: &Value) -> u64 {
    record["pid"].as_u64().unwrap()
}

fn argv_of(record: &Value) -> Vec<String> {
    serde_json::from_value(record["argv"].clone()).unwrap()
}

fn kill_pid(pid: u64) {
    let status = if cfg!(windows) {
        Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .status()
    } else {
        Command::new("kill").args(["-9", &pid.to_string()]).status()
    };
    assert!(status.unwrap().success(), "could not kill {pid}");
}

#[cfg(windows)]
fn alive(pid: u64) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

#[test]
fn tc_host_01_killed_child_is_restarted() {
    let fixture = Fixture::start(&[], &[]);
    let first = fixture.start_record(0);
    fixture.wait_ready(1);
    kill_pid(pid_of(&first));
    let second = fixture.start_record(1);
    assert_ne!(pid_of(&first), pid_of(&second));
}

#[cfg(windows)]
#[test]
fn tc_host_02_killed_host_takes_the_child_with_it() {
    let mut fixture = Fixture::start(&[], &[]);
    let child = pid_of(&fixture.start_record(0));
    fixture.host.kill().unwrap();
    fixture.host.wait().unwrap();
    wait_until(|| (!alive(child)).then_some(()));
}

#[test]
fn tc_host_03_rotate_token_reaches_the_first_spawn_only() {
    let fixture = Fixture::start(&["--port", "4321", "--rotate-token", "--hide-token"], &[]);
    let first = fixture.start_record(0);
    fixture.wait_ready(1);
    kill_pid(pid_of(&first));
    let second = fixture.start_record(1);
    assert_eq!(
        (argv_of(&first), argv_of(&second)),
        (
            vec![
                "--port".to_owned(),
                "4321".into(),
                "--rotate-token".into(),
                "--hide-token".into()
            ],
            vec!["--port".to_owned(), "4321".into(), "--hide-token".into()],
        )
    );
}

#[test]
fn child_that_fails_before_ready_ends_the_host_with_its_code() {
    let mut fixture = Fixture::start(&["--port", "0"], &[("FAKE_EXIT", "3")]);
    assert_eq!(fixture.wait_exit().code(), Some(3));
    assert!(
        !fixture.dir.join("start-1.json").exists(),
        "a failed first start was retried"
    );
}

#[test]
fn board_log_gets_child_output_with_the_token_redacted() {
    let fixture = Fixture::start(&[], &[]);
    fixture.start_record(0);
    let log = fixture.dir.join("board.log");
    let text = wait_until(|| {
        std::fs::read_to_string(&log)
            .ok()
            .filter(|t| t.contains("server running at"))
    });
    assert!(
        !text.contains("SECRET123") && text.contains("token=<redacted>"),
        "{text}"
    );
}

#[test]
fn rpc_env_reaches_node_even_without_rust_services() {
    let fixture = Fixture::start(&[], &[("PIXEL_AGENTS_RPC_SECRET", "inherited")]);
    let first = fixture.start_record(0);
    assert_eq!(
        (first["rpcEnv"].clone(), first["inheritedSecret"].clone()),
        (
            serde_json::json!([
                "PIXEL_AGENTS_RPC",
                "PIXEL_AGENTS_RPC_GENERATION",
                "PIXEL_AGENTS_RPC_HOST_PID",
                "PIXEL_AGENTS_RPC_SECRET"
            ]),
            serde_json::json!(false)
        )
    );
}

#[test]
fn rpc_env_reaches_node_when_a_service_runs_in_rust() {
    let fixture = Fixture::start(&[], &[("PIXEL_AGENTS_RUST_SERVICES", "voice")]);
    let first = fixture.start_record(0);
    assert_eq!(
        first["rpcEnv"],
        serde_json::json!([
            "PIXEL_AGENTS_RPC",
            "PIXEL_AGENTS_RPC_GENERATION",
            "PIXEL_AGENTS_RPC_HOST_PID",
            "PIXEL_AGENTS_RPC_SECRET"
        ])
    );
}

#[test]
fn rpc_env_names_the_host_pid_not_an_inherited_one() {
    let fixture = Fixture::start(&[], &[("PIXEL_AGENTS_RPC_HOST_PID", "1")]);
    let first = fixture.start_record(0);
    assert_eq!(
        first["hostPid"],
        serde_json::json!(fixture.host.id().to_string())
    );
}

#[test]
fn tc_host_04_configuration_exit_is_not_restarted_and_ends_the_host() {
    // Start 0 gets ready and is killed; start 1 refuses its configuration (78).
    let mut fixture = Fixture::start(&[], &[("FAKE_EXIT_AT", "1")]);
    let first = fixture.start_record(0);
    fixture.wait_ready(1);
    kill_pid(pid_of(&first));
    fixture.start_record(1);
    let code = fixture.wait_exit().code();
    let log = std::fs::read_to_string(fixture.dir.join("board.log")).unwrap_or_default();
    assert_eq!(
        (
            code,
            fixture.dir.join("start-2.json").exists(),
            log.contains("rust_service_not_ported: workItems") && log.contains("exit 78"),
        ),
        (Some(78), false, true),
        "{log}"
    );
}

#[test]
fn tc_rpc_11_each_spawn_gets_the_next_generation() {
    let fixture = Fixture::start(&[], &[]);
    let first = fixture.start_record(0);
    fixture.wait_ready(1);
    kill_pid(pid_of(&first));
    let second = fixture.start_record(1);
    assert_eq!(
        (first["generation"].clone(), second["generation"].clone()),
        (serde_json::json!("1"), serde_json::json!("2"))
    );
}
