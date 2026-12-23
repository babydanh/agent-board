//! An Orchestra server in a temporary folder, for the tests of the server and of each feature.
#![allow(dead_code, reason = "each test file uses its part")]

use std::path::PathBuf;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use pa_domain::company::native_launch::RunnerCommand;
use pa_server::orchestra::{Config, Running, serve};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const WAIT: Duration = Duration::from_secs(15);

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Lab {
    pub root: PathBuf,
    pub server: Running,
}

pub fn config(root: &std::path::Path) -> Config {
    // A new field of `Config` needs a line here only when a test must replace what it names.
    Config {
        claude: env!("CARGO_BIN_EXE_pa-server-fake-claude").into(),
        // Never the installed omp: that one asks the providers.
        omp: Some(fake_omp(root)),
        // Never the user's: that one runs their profile and keeps a history.
        shell: Some(plain_shell()),
        // Never the real `CLAUDE_CONFIG_DIR`: it holds the user's sessions.
        claude_home: root.join("home").join(".claude"),
        // Never the user's herdr.
        herdr: None,
        // Never the real service, and never the key the user keeps in the registry.
        voice: pa_services::Settings {
            groq_url: "http://127.0.0.1:1/never".to_owned(),
            reg: root.join("no-reg.exe"),
            ..pa_services::Settings::default()
        },
        ..Config::new(root.join("home"), root.join("dist"))
    }
}

/// Answers with the file `omp-usage.json` of the lab and notes every reading in `omp-usage.json.log`.
fn fake_omp(root: &std::path::Path) -> RunnerCommand {
    let file = root.join("omp-usage.json").to_string_lossy().into_owned();
    RunnerCommand {
        file: env!("CARGO_BIN_EXE_pa-server-fake-claude").to_owned(),
        args: vec!["--answer-with".to_owned(), file],
    }
}

fn plain_shell() -> RunnerCommand {
    let (file, args) = if cfg!(windows) {
        ("cmd.exe", ["/D", "/K"].as_slice())
    } else {
        ("/bin/sh", [].as_slice())
    };
    RunnerCommand {
        file: file.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
    }
}

impl Lab {
    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    /// A lab whose server starts from a changed `Config`.
    pub async fn with(change: impl FnOnce(&mut Config)) -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-server-orchestra-{id}"));
        std::fs::create_dir_all(root.join("dist").join("assets")).unwrap();
        std::fs::create_dir_all(root.join("project")).unwrap();
        std::fs::write(root.join("dist").join("index.html"), "<!doctype html>page").unwrap();
        std::fs::write(root.join("dist").join("assets").join("a.js"), "let a").unwrap();
        std::fs::write(root.join("secret.txt"), "secret").unwrap();
        let mut wanted = config(&root);
        change(&mut wanted);
        let server = serve(wanted).await.unwrap();
        Self { root, server }
    }

    pub fn token(&self) -> &str {
        self.server.token_url.split_once("?token=").unwrap().1
    }

    pub async fn dial(&self, token: &str, headers: &[(&'static str, &str)]) -> Result<Ws, Error> {
        let port = self.server.port;
        let url = format!("ws://127.0.0.1:{port}/ws/orchestra?token={token}");
        let mut request = url.into_client_request().unwrap();
        for (name, value) in headers {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
        Ok(tokio_tungstenite::connect_async(request).await?.0)
    }

    pub async fn connect(&self) -> Ws {
        self.dial(self.token(), &[]).await.unwrap()
    }

    /// Lists the account "Công ty"; its config folder.
    pub fn account(&self) -> PathBuf {
        let dir = self.root.join("claude-work");
        std::fs::create_dir_all(&dir).unwrap();
        let file = self.root.join("home/.pixel-agents/orchestra-accounts.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let list = json!([{ "name": "Công ty", "dir": dir }]);
        std::fs::write(file, list.to_string()).unwrap();
        dir
    }

    /// A socket past its snapshot, with one conductor.
    pub async fn with_conductor(&self) -> Ws {
        let mut ws = self.connect().await;
        assert_eq!(
            next(&mut ws).await,
            json!({ "type": "snapshot", "orchestras": [] })
        );
        let folder = self.root.join("project");
        ask(
            &mut ws,
            "create",
            &json!({ "type": "create", "name": "Cáo", "folder": folder }),
        )
        .await;
        assert_eq!(
            until(&mut ws, |m| m["type"] == "ack").await["commandId"],
            "create"
        );
        ws
    }

    pub async fn http(&self, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", self.server.port))
            .await
            .unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        tokio::time::timeout(WAIT, stream.read_to_end(&mut answer))
            .await
            .unwrap()
            .unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }

    pub async fn get(&self, path: &str) -> String {
        self.http(&format!(
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        ))
        .await
    }

    pub async fn end(self) {
        self.server.shutdown().await;
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

pub fn refused_with(result: Result<Ws, Error>) -> u16 {
    match result {
        Err(Error::Http(response)) => response.status().as_u16(),
        other => panic!("not refused: {other:?}"),
    }
}

pub async fn next(ws: &mut Ws) -> Value {
    loop {
        let frame = tokio::time::timeout(WAIT, ws.next())
            .await
            .expect("a frame")
            .expect("open")
            .unwrap();
        if let Message::Text(text) = frame {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

pub async fn until(ws: &mut Ws, mut wanted: impl FnMut(&Value) -> bool) -> Value {
    loop {
        let message = next(ws).await;
        if wanted(&message) {
            return message;
        }
    }
}

pub async fn ask(ws: &mut Ws, id: &str, command: &Value) {
    let mut command = command.clone();
    command["commandId"] = json!(id);
    ws.send(Message::text(command.to_string())).await.unwrap();
}
