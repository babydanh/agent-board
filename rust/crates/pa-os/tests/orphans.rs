//! A child started to die with the app does, however the app ends.
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used, clippy::print_stdout)]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

use pa_os::tree;

const ROLE: &str = "PA_ORPHAN_PARENT";

/// The app's part, run in a process of its own: starts a long child and never ends by itself.
#[tokio::test]
async fn parent_role() {
    if std::env::var_os(ROLE).is_none() {
        return;
    }
    let mut command = tokio::process::Command::new("sleep");
    command.arg("600");
    let spawned = tree::spawn_with_app(command).expect("sleep starts");
    println!("child {}", spawned.child.id().unwrap_or_default());
    tokio::time::sleep(Duration::from_secs(600)).await;
}

fn alive(pid: u32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let state = stat
        .rsplit_once(") ")
        .map(|(_, rest)| rest.starts_with('Z'));
    state == Some(false)
}

fn left_behind(signal: &str) -> bool {
    let mut parent = Command::new(std::env::current_exe().expect("this test"))
        .args(["--exact", "parent_role", "--nocapture"])
        .env(ROLE, "1")
        .stdout(Stdio::piped())
        .spawn()
        .expect("the parent starts");
    let lines = BufReader::new(parent.stdout.take().expect("piped")).lines();
    let mut pids = lines.map_while(Result::ok).filter_map(|line| {
        let (_, pid) = line.split_once("child ")?;
        pid.trim().parse::<u32>().ok()
    });
    let child = pids.next().expect("the child's pid");
    assert!(alive(child));
    let sent = Command::new("kill")
        .args([signal, &parent.id().to_string()])
        .status();
    assert!(sent.expect("kill runs").success());
    let _ = parent.wait();
    for _ in 0..100 {
        if !alive(child) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = Command::new("kill")
        .args(["-KILL", &child.to_string()])
        .status();
    true
}

#[test]
fn no_child_outlives_a_stopped_app() {
    assert!(!left_behind("-TERM"));
}

#[test]
fn no_child_outlives_a_killed_app() {
    assert!(!left_behind("-KILL"));
}

/// The signal is sent when the starting thread ends, and a runtime's threads come and go.
#[tokio::test]
async fn a_child_outlives_the_thread_that_asked_for_it() {
    let runtime = tokio::runtime::Handle::current();
    let asking = std::thread::spawn(move || {
        let _inside = runtime.enter();
        let mut command = tokio::process::Command::new("sleep");
        command.arg("600");
        tree::spawn_with_app(command).expect("sleep starts")
    });
    let spawned = asking.join().expect("the thread ends");
    std::thread::sleep(Duration::from_millis(500));
    let child = spawned.child.id().unwrap_or_default();
    let lives = alive(child);
    spawned.tree.kill();
    assert!(lives);
}
