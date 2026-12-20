//! Unit tests of the local git guard's timer.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{Guard, Scan};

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
