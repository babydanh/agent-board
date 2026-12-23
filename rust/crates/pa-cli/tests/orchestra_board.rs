//! The app starts the Board engine as a process of its own, once, and ends only the one it started.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use pa_server::orchestra::{Board, BoardSettings, Engine};

fn temp_home() -> PathBuf {
    let id = pa_os::system::random_uuid().unwrap();
    let home = std::env::temp_dir().join(format!("pa-cli-board-{id}"));
    std::fs::create_dir_all(home.join("project")).unwrap();
    home
}

fn board(home: &Path) -> Board {
    let project = home.join("project").to_string_lossy().into_owned();
    let engine = Engine {
        program: env!("CARGO_BIN_EXE_pixel-agents").into(),
        dist: home.join("dist"),
        args: ["--no-browser-reaper", "--workspace", &project]
            .map(str::to_owned)
            .to_vec(),
    };
    let settings = BoardSettings {
        engine: Some(engine),
        port: 0,
    };
    Board::new(home.to_path_buf(), settings)
}

#[tokio::test(flavor = "multi_thread")]
async fn one_engine_serves_every_app_and_only_the_one_started_here_is_ended() {
    let home = temp_home();
    let first = board(&home);
    let (one, two) = tokio::join!(first.target(), first.target());
    let one = one.unwrap();
    assert_eq!(one.pid, two.unwrap().pid);
    assert_ne!(one.pid, std::process::id());

    // Its address is not written down yet, as while it starts: it is waited for, not doubled.
    let files = home.join(".pixel-agents");
    let hidden = home.join("hidden");
    std::fs::rename(files.join("servers"), &hidden).unwrap();
    std::fs::rename(files.join("server.json"), home.join("server.json")).unwrap();
    let late = board(&home);
    let back = async {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        let _ = std::fs::remove_dir_all(files.join("servers"));
        std::fs::rename(&hidden, files.join("servers")).unwrap();
        std::fs::rename(home.join("server.json"), files.join("server.json")).unwrap();
    };
    let (found, ()) = tokio::join!(late.target(), back);
    assert_eq!(found.unwrap().pid, one.pid);

    // The app was closed and opened again: the same engine, still known as the app's own.
    let again = board(&home);
    assert_eq!(again.target().await.unwrap().pid, one.pid);
    assert!(again.is_ours());

    // A Board somebody else started is never ended.
    let note = home.join(".pixel-agents").join("orchestra-board.json");
    let kept = std::fs::read(&note).unwrap();
    std::fs::remove_file(&note).unwrap();
    assert!(!again.is_ours());
    again.stop().await.unwrap();
    assert_eq!(first.find().await.unwrap().unwrap().pid, one.pid);

    std::fs::write(&note, kept).unwrap();
    again.stop().await.unwrap();
    assert!(first.find().await.unwrap().is_none());
    let _ = std::fs::remove_dir_all(home);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_cannot_start_says_so() {
    let home = temp_home();
    let mut settings = BoardSettings {
        engine: Some(Engine {
            program: env!("CARGO_BIN_EXE_pixel-agents").into(),
            dist: home.join("dist"),
            args: vec!["--workspace".to_owned()],
        }),
        port: 0,
    };
    let stopped = Board::new(home.clone(), settings.clone()).target().await;
    assert!(stopped.unwrap_err().contains("--workspace"));
    settings.engine.as_mut().unwrap().program = home.join("missing.exe");
    let missing = Board::new(home.clone(), settings).target().await;
    assert!(missing.unwrap_err().contains("Không khởi động được"));
    let _ = std::fs::remove_dir_all(home);
}
