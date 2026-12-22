//! A released tree whose processes all ended keeps no Job Object handle (task 3.3 review). A test
//! binary of its own: it counts this process's handles, which tests running beside it would move.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use pa_services::runners::tree::spawn_tree;
use tokio::io::AsyncWriteExt;

fn fake_cli() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pa-fake-cli"))
}

#[expect(unsafe_code, reason = "GetProcessHandleCount")]
fn handle_count() -> u32 {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    let mut count = 0;
    // SAFETY: the pseudo handle of this process and a live u32 for the answer.
    let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) };
    assert_ne!(ok, 0, "GetProcessHandleCount failed");
    count
}

/// Starts the fake with an empty script, waits for its exit and releases its tree.
async fn finished_and_released() {
    let mut spawned = spawn_tree(fake_cli().as_os_str(), &[], &std::env::temp_dir()).unwrap();
    let mut stdin = spawned.child.stdin.take().unwrap();
    stdin.write_all(b"{}").await.unwrap();
    drop(stdin);
    spawned.child.wait().await.unwrap();
    spawned.tree.release();
}

#[tokio::test]
async fn releasing_a_tree_whose_processes_ended_should_keep_no_handle() {
    for _ in 0..3 {
        finished_and_released().await;
    }
    let before = handle_count();
    for _ in 0..40 {
        finished_and_released().await;
    }
    let grown = handle_count().saturating_sub(before);
    assert!(grown < 20, "{grown} handles more after 40 released trees");
}
