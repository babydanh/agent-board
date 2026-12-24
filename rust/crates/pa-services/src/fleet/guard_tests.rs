//! Unit tests of the local git guard's timer.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{Guard, Running, Scan};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pa-fleet-guard-{name}-{}",
        super::super::hub::random_uuid()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A git-guard that logs its start and end around a 1.5 s scan, then prints a good report.
fn slow_guard(dir: &Path) -> PathBuf {
    let script = dir.join("git-guard.cjs");
    let log = dir.join("runs.log");
    std::fs::write(
        &script,
        format!(
            "const fs = require('node:fs');\n\
             const log = {log:?};\n\
             fs.appendFileSync(log, 'start\\n');\n\
             setTimeout(() => {{\n\
               fs.appendFileSync(log, 'end\\n');\n\
               process.stdout.write(JSON.stringify({{ machine: 'local', repos: [], risks: [] }}));\n\
             }}, 1500);\n",
            log = log.to_string_lossy()
        ),
    )
    .expect("script");
    script
}

fn runs(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("runs.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn a_start_of_the_same_scan_while_it_runs_leaves_the_scan_alone() {
    let dir = temp_dir("restart");
    // The prune script lives under this home: none, so nothing of the operator's runs.
    let guard = Guard::new(dir.clone());
    let scan = || Scan {
        node: "node".to_owned(),
        script: slow_guard(&dir),
        roots: vec![dir.to_string_lossy().into_owned()],
    };
    guard.start(scan(), |_| {});
    let started = tokio::time::timeout(Duration::from_secs(20), async {
        while runs(&dir).is_empty() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(started.is_ok(), "the first scan never started");
    // A resync starts it again while the scan (a `--fetch --backup` one) is in flight.
    guard.start(scan(), |_| {});
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(runs(&dir), vec!["start", "end"]);
    assert!(guard.snapshot().is_some());
    guard.stop();
    drop(Arc::clone(&guard));
    let _ = std::fs::remove_dir_all(dir);
}

/// The in-flight flag the scan started last resets when its marker drops.
fn in_flight_flag(guard: &Guard) -> Arc<std::sync::atomic::AtomicBool> {
    let timer = super::lock(&guard.timer);
    Arc::clone(&timer.as_ref().expect("a timer").running)
}

async fn wait_for_starts(dir: &Path, count: usize) {
    let started = tokio::time::timeout(Duration::from_secs(20), async {
        while runs(dir).iter().filter(|line| *line == "start").count() < count {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    assert!(started.is_ok(), "scan {count} never started");
}

#[tokio::test]
async fn a_late_end_of_an_aborted_scan_never_marks_the_next_one_idle() {
    let dir = temp_dir("late");
    let guard = Guard::new(dir.clone());
    let script = slow_guard(&dir);
    let scan = |root: &str| Scan {
        node: "node".to_owned(),
        script: script.clone(),
        roots: vec![root.to_owned()],
    };
    guard.start(scan("a"), |_| {});
    wait_for_starts(&dir, 1).await;
    let first = in_flight_flag(&guard);
    // Other roots: the first scan is aborted and a second one starts.
    guard.start(scan("b"), |_| {});
    wait_for_starts(&dir, 2).await;
    // The aborted scan's marker drops only now (an abort can land after the next scan began).
    drop(Running::set(&first));
    // A resync of the scan in flight leaves it alone.
    guard.start(scan("b"), |_| {});
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(runs(&dir), vec!["start", "start", "end"]);
    guard.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_scan_without_roots_runs_nothing() {
    let dir = temp_dir("noroots");
    let guard = Guard::new(dir.clone());
    // The script would scan its working directory: no roots must mean no scan at all.
    let scan = Scan {
        node: "node".to_owned(),
        script: slow_guard(&dir),
        roots: Vec::new(),
    };
    guard.start(scan, |_| {});
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(runs(&dir), Vec::<String>::new());
    assert!(guard.snapshot().is_none());
    guard.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_failed_scan_says_why_without_a_password() {
    let dir = temp_dir("why");
    let script = dir.join("git-guard.cjs");
    let line = "git-guard: cannot fetch https://me:s3cret@host/x.git";
    std::fs::write(
        &script,
        format!("console.error({line:?}); console.error('more'); process.exit(1);"),
    )
    .expect("script");
    let scan = Scan {
        node: "node".to_owned(),
        script,
        roots: vec![dir.to_string_lossy().into_owned()],
    };
    let said = super::run_guard(&scan, false).await.expect_err("failed");
    assert_eq!(
        said,
        "Local git-guard exited with 1: git-guard: cannot fetch https://host/x.git"
    );
    let _ = std::fs::remove_dir_all(dir);
}
