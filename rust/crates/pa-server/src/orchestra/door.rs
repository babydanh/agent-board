//! The file a window of its own finds the running server by: `orchestra-server.json` beside
//! `orchestra.json`, for this user only. It holds the token, so it is never logged or shown.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::discovery::{SERVER_JSON_DIR, persist};

const FILE_NAME: &str = "orchestra-server.json";

pub(super) struct Door {
    file: PathBuf,
}

impl Door {
    /// Says where the server is. Without the file the page still works, so a failure is only told.
    pub(super) fn open(home: &Path, port: u16, token: &str) -> Self {
        let dir = home.join(SERVER_JSON_DIR);
        let file = dir.join(FILE_NAME);
        let said = json!({ "port": port, "pid": std::process::id(), "token": token });
        if let Err(error) = persist(&dir, &file, said.to_string().as_bytes()) {
            eprintln!("[Orchestra] a window of its own cannot find this server: {error}");
        }
        Self { file }
    }

    /// Takes the file away, unless another server has said its own there since.
    pub(super) fn close(&self) {
        let said = std::fs::read(&self.file).unwrap_or_default();
        let said = serde_json::from_slice::<Value>(&said).unwrap_or_default();
        if said["pid"] == std::process::id() {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}
