//! The `--engine rust` board run (task 3.10 a): discovery files written at
//! start and removed at stop, the rotate refusal, argument errors. Every test
//! uses its own temp home, never the operator's `~/.pixel-agents`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use pa_server::engine::{Launch, run_with};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("pa-server-engine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    home
}

fn launch(home: &Path, argv: &[&str]) -> Launch {
    Launch {
        argv: argv.iter().map(|a| (*a).to_owned()).collect(),
        home: home.to_path_buf(),
        dist_root: home.join("no-dist"),
    }
}

async fn wait_for(path: &Path) -> Value {
    for _ in 0..200 {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(value) = serde_json::from_str::<Value>(&text)
        {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{} never appeared", path.display());
}

async fn get(port: u64, path: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", u16::try_from(port).unwrap()))
        .await
        .unwrap();
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

#[tokio::test]
async fn a_board_writes_its_discovery_files_and_removes_them_on_stop() {
    let home = temp_home("lifecycle");
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let board = tokio::spawn(run_with(
        launch(&home, &["--allowed-host", "Proxy.Example"]),
        async move {
            let _ = stopped.await;
        },
    ));
    let pointer = home.join(".pixel-agents").join("server.json");
    let config = wait_for(&pointer).await;
    let port = config["port"].as_u64().unwrap();
    let token =
        std::fs::read_to_string(home.join(".pixel-agents").join("standalone-token")).unwrap();
    assert_eq!(config["token"], token.trim());
    assert_eq!(config["pid"], std::process::id());
    assert_eq!(config["servesSpa"], true);
    assert_eq!(config["protocol"], 1);
    assert_eq!(
        config["standalone"],
        json!({ "terminal": true, "host": "127.0.0.1", "allowedHosts": ["proxy.example"] })
    );
    let entry = home
        .join(".pixel-agents")
        .join("servers")
        .join(format!("{}-{port}.json", std::process::id()));
    assert_eq!(wait_for(&entry).await, config);
    assert!(get(port, "/api/health").await.contains("\"status\":\"ok\""));

    stop.send(()).unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(10), board)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert!(!pointer.exists(), "server.json is removed at stop");
    assert!(!entry.exists(), "the registry entry is removed at stop");
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn rotate_refuses_while_a_live_standalone_server_holds_the_old_token() {
    let home = temp_home("rotate");
    let servers = home.join(".pixel-agents").join("servers");
    std::fs::create_dir_all(&servers).unwrap();
    // This test process is alive, so its entry survives the prune.
    let live = json!({ "port": 4321, "pid": std::process::id(), "token": "old-token-0123456789", "startedAt": 1, "servesSpa": true, "protocol": 1 });
    std::fs::write(servers.join("live.json"), live.to_string()).unwrap();
    let code = run_with(launch(&home, &["--rotate-token"]), std::future::pending()).await;
    assert_eq!(code, 1);
    assert!(
        !home.join(".pixel-agents").join("standalone-token").exists(),
        "the token is not rotated"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn bad_arguments_exit_1_and_help_exits_0() {
    let home = temp_home("args");
    assert_eq!(
        run_with(launch(&home, &["--port", "70000"]), std::future::pending()).await,
        1
    );
    assert_eq!(
        run_with(launch(&home, &["--help"]), std::future::pending()).await,
        0
    );
    assert!(
        !home.join(".pixel-agents").exists(),
        "nothing is written before the arguments parse"
    );
    let _ = std::fs::remove_dir_all(&home);
}
