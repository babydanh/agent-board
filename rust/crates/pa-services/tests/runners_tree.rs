//! The process tree the runners start (task 3.3): the root is in its tree before it runs, a stop
//! reaches its children, a released tree leaves them alone.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::Duration;

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs};
use pa_services::runners::tree::{Spawned, spawn_tree};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn fake_cli() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pa-fake-cli"))
}

fn here() -> PathBuf {
    std::env::temp_dir()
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

type Lines = tokio::io::Lines<BufReader<tokio::process::ChildStdout>>;

/// Spawns the fake with `script` on stdin; returns the process, its tree and its stdout lines.
async fn run_script(script: &str) -> (Spawned, Lines) {
    let mut spawned = spawn_tree(fake_cli().as_os_str(), &[], &here()).expect("fake_cli spawns");
    let mut stdin = spawned.child.stdin.take().expect("stdin piped");
    stdin
        .write_all(script.as_bytes())
        .await
        .expect("script written");
    drop(stdin);
    let lines = BufReader::new(spawned.child.stdout.take().expect("stdout piped")).lines();
    (spawned, lines)
}

async fn child_pid(lines: &mut Lines) -> u32 {
    let first = lines.next_line().await.expect("read").expect("a line");
    let value: serde_json::Value = serde_json::from_str(&first).expect("json line");
    u32::try_from(value["childPid"].as_u64().expect("a child pid")).expect("pid fits")
}

fn stop_pid(pid: u32) {
    #[cfg(windows)]
    let done = std::process::Command::new(pa_os::system::system_program("taskkill.exe"))
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output();
    #[cfg(not(windows))]
    let done = std::process::Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .output();
    drop(done);
}

#[tokio::test]
async fn a_missing_program_should_fail_with_not_found() {
    let error = spawn_tree(std::ffi::OsStr::new("pa-no-such-program-3-3"), &[], &here())
        .expect_err("no such program");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

#[tokio::test]
async fn a_spawned_process_should_run_with_piped_output_and_its_exit_code() {
    let (mut spawned, mut lines) = run_script(r#"{"lines":["hello"],"exit":3}"#).await;
    assert_eq!(
        lines.next_line().await.expect("read").as_deref(),
        Some("hello")
    );
    let status = spawned.child.wait().await.expect("wait");
    assert_eq!(status.code(), Some(3));
}

#[tokio::test]
async fn kill_should_stop_the_process_and_the_child_it_started() {
    let (mut spawned, mut lines) = run_script(r#"{"spawnChild":true,"hold":true}"#).await;
    let child = child_pid(&mut lines).await;
    assert!(alive(child));
    spawned.tree.kill();
    tokio::time::timeout(Duration::from_secs(10), spawned.child.wait())
        .await
        .expect("the root process ended")
        .expect("wait");
    let gone = gone_within(child, Duration::from_secs(10)).await;
    stop_pid(child);
    assert!(gone, "the child outlived the kill");
}

#[tokio::test]
async fn a_second_kill_should_do_nothing() {
    let (mut spawned, _lines) = run_script(r#"{"hold":true}"#).await;
    spawned.tree.kill();
    spawned.tree.kill();
    tokio::time::timeout(Duration::from_secs(10), spawned.child.wait())
        .await
        .expect("ended")
        .expect("wait");
}

#[tokio::test]
async fn a_child_started_at_once_should_still_be_reached_by_one_kill() {
    // The child starts before anything could put it in the tree after the fact.
    let (mut spawned, mut lines) = run_script(r#"{"spawnChild":true,"sleepMs":120000}"#).await;
    let child = child_pid(&mut lines).await;
    spawned.tree.kill();
    tokio::time::timeout(Duration::from_secs(10), spawned.child.wait())
        .await
        .expect("ended")
        .expect("wait");
    let gone = gone_within(child, Duration::from_secs(10)).await;
    stop_pid(child);
    assert!(gone);
}

#[tokio::test]
async fn release_should_let_the_child_of_a_finished_process_live_on() {
    let (mut spawned, mut lines) = run_script(r#"{"spawnChild":true}"#).await;
    let child = child_pid(&mut lines).await;
    spawned.child.wait().await.expect("wait");
    spawned.tree.release();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let survived = alive(child);
    // Stopped before asserting: the stray child would sleep for two minutes.
    stop_pid(child);
    assert!(survived, "the child died with its parent's tree");
}
