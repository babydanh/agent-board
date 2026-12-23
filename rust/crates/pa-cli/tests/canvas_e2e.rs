//! Not a check of its own: the server the desktop app runs (the canvas, the conductors and the
//! Board engine behind the relay), held up for the headless end-to-end run
//! `openspec/changes/board-canvas/tools/e2e-board.mjs`. No window is involved.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;

use pa_server::orchestra::{BoardSettings, Config, Engine, serve};

fn given(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "started by e2e-board.mjs, which closes its stdin to end it"]
async fn serve_the_canvas_until_stdin_closes() {
    let home = given("PA_E2E_HOME");
    let dist = given("PA_E2E_DIST");
    let workspace = given("PA_E2E_WORKSPACE").to_string_lossy().into_owned();
    let mut config = Config::new(home.clone(), dist.join("webview"));
    config.claude = home.join("no-claude").into();
    config.herdr = None;
    config.board = Some(BoardSettings {
        engine: Some(Engine {
            program: env!("CARGO_BIN_EXE_pixel-agents").into(),
            dist,
            args: ["--no-browser-reaper", "--workspace", &workspace]
                .map(str::to_owned)
                .to_vec(),
        }),
        port: 0,
    });
    let server = serve(config).await.unwrap();
    println!("URL {}", server.token_url);
    let ended = tokio::task::spawn_blocking(|| std::io::stdin().lines().count()).await;
    ended.unwrap();
    server.board().unwrap().stop().await.unwrap();
    server.shutdown().await;
}
