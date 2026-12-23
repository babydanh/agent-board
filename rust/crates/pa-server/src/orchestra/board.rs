//! The Board behind the page: the one that already runs for this home, else the Rust engine started
//! as a process of its own. There is never a second one next to a live one.
//!
//! The engine outlives the app unless the user says otherwise: its agents die with it. A note beside
//! the Board's files names the engine this app started, so a later start still knows its own.

use std::fs::{self, File};
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs as _, Signal, SignalTarget};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep, timeout};

use crate::auth;
use crate::discovery::{self, SERVER_JSON_DIR, SERVER_JSON_NAME, ServerConfig};
use crate::engine::pid_alive;

const NOTE: &str = "orchestra-board.json";
const LOG: &str = "orchestra-board.log";
/// Longest the engine may take until it answers (services, first folder).
const START_WITHIN: Duration = Duration::from_mins(1);
const LOOK_EVERY: Duration = Duration::from_millis(100);
const HEALTH_WITHIN: Duration = Duration::from_secs(3);
/// More than the health answer ever is.
const HEALTH_BYTES: u64 = 4096;
const STOP_WITHIN: Duration = Duration::from_secs(5);
/// Read by the engine for the folder that holds `webview` and the omp bridge; nothing runs the file.
const CLI_JS_ENV: &str = "PIXEL_AGENTS_CLI_JS";

/// Where the engine reads its home, as `engine::home_dir` does.
const HOME_ENV: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// The engine to start when no Board runs.
#[derive(Debug, Clone)]
pub struct Engine {
    /// The `pixel-agents` program.
    pub program: PathBuf,
    /// The folder with `webview`, `company-omp-bridge.mjs` and `company-pty-host.js`.
    pub dist: PathBuf,
    /// More arguments of the Board.
    pub args: Vec<String>,
}

/// How the app gets its Board.
#[derive(Debug, Clone)]
pub struct BoardSettings {
    /// `None` only uses a Board that already runs.
    pub engine: Option<Engine>,
    /// The engine's port; a free one when it is 0 or taken.
    pub port: u16,
}

/// Where a live Board answers.
#[derive(Debug, Clone)]
pub struct Target {
    /// Its address, without the scheme.
    pub authority: String,
    /// Its process.
    pub pid: u32,
    /// Its access; `ServerConfig` keeps the token out of every `Debug`.
    pub(super) config: ServerConfig,
}

/// The engine this app started: a pid alone could be another process by now.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Note {
    pid: u32,
    start_time_ms: u64,
}

/// The Board of one home.
#[derive(Debug)]
pub struct Board {
    home: PathBuf,
    settings: BoardSettings,
    /// The last one that answered. Holding the lock is having the only search or start in flight.
    known: Mutex<Option<Target>>,
}

impl Board {
    /// Looks for nothing yet.
    #[must_use]
    pub fn new(home: PathBuf, settings: BoardSettings) -> Self {
        Self {
            home,
            settings,
            known: Mutex::new(None),
        }
    }

    /// The Board to talk to; started when none runs.
    ///
    /// # Errors
    /// Why there is none, for the user.
    pub async fn target(&self) -> Result<Target, String> {
        let mut known = self.known.lock().await;
        if let Some(target) = known.as_ref()
            && pid_alive(target.pid)
        {
            return Ok(target.clone());
        }
        let target = match self.find().await? {
            Some(target) => target,
            None => self.start().await?,
        };
        Ok(known.insert(target).clone())
    }

    /// Forgets a Board that no longer takes connections, so the next [`Self::target`] looks again.
    pub(super) async fn forget(&self, gone: &Target) {
        let mut known = self.known.lock().await;
        if known
            .as_ref()
            .is_some_and(|known| known.config == gone.config)
        {
            *known = None;
        }
    }

    /// The Board that runs for this home.
    ///
    /// # Errors
    /// One runs but does not answer: starting another would put two on the same files.
    pub async fn find(&self) -> Result<Option<Target>, String> {
        let mut entries = discovery::read_and_prune_registry(&self.home, &pid_alive);
        entries.extend(self.pointer());
        entries.retain(|entry| entry.serves_spa);
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.started_at));
        let Some(newest) = entries.first() else {
            return Ok(None);
        };
        let silent = format!("Board đang chạy (PID {}) nhưng không trả lời.", newest.pid);
        for config in entries {
            let target = Target {
                authority: authority(&config),
                pid: config.pid,
                config,
            };
            if answers(&target).await {
                return Ok(Some(target));
            }
        }
        Err(silent)
    }

    /// Whether the live Board is the engine this app started, now or in an earlier run.
    pub async fn is_ours(&self) -> bool {
        self.ours().await.is_some()
    }

    /// Ends the engine this app started, and with it the agents it runs; leaves any other Board alone.
    pub async fn stop(&self) {
        let mut known = self.known.lock().await;
        let Some((target, start_time_ms)) = self.ours().await else {
            return;
        };
        let pid = target.pid;
        let process = SignalTarget::Process { pid, start_time_ms };
        if let Err(error) = NativeOs.signal(process, Signal::Terminate) {
            eprintln!("[Orchestra] cannot stop the Board: {error}");
            return;
        }
        let gone = async {
            while pid_alive(pid) {
                sleep(LOOK_EVERY).await;
            }
        };
        if timeout(STOP_WITHIN, gone).await.is_ok() {
            discovery::remove_discovery(&self.home, &target.config);
            let _ = fs::remove_file(self.dir().join(NOTE));
        }
        *known = None;
    }

    async fn ours(&self) -> Option<(Target, u64)> {
        let note = fs::read(self.dir().join(NOTE)).ok()?;
        let note: Note = serde_json::from_slice(&note).ok()?;
        let target = self.find().await.ok()??;
        let same = target.pid == note.pid && start_time(note.pid) == Some(note.start_time_ms);
        same.then_some((target, note.start_time_ms))
    }

    fn dir(&self) -> PathBuf {
        self.home.join(SERVER_JSON_DIR)
    }

    /// `server.json`, for a Board that could not write its registry entry.
    fn pointer(&self) -> Option<ServerConfig> {
        let text = fs::read(self.dir().join(SERVER_JSON_NAME)).ok()?;
        let value: Value = serde_json::from_slice(&text).ok()?;
        let config: ServerConfig =
            discovery::is_server_config(&value).then(|| serde_json::from_value(value).ok())??;
        pid_alive(config.pid).then_some(config)
    }

    async fn start(&self) -> Result<Target, String> {
        let engine = self.settings.engine.as_ref();
        let engine = engine.ok_or("Chưa có Board nào đang chạy.")?;
        let log = self.dir().join(LOG);
        let mut child = self
            .spawn(engine, &log)
            .map_err(|error| format!("Không khởi động được Board: {error}"))?;
        self.note(&child);
        let deadline = Instant::now() + START_WITHIN;
        loop {
            // Whoever answers will do: another Board may have been started in the meantime.
            if let Ok(Some(target)) = self.find().await {
                return Ok(target);
            }
            if !matches!(child.try_wait(), Ok(None)) {
                return Err(format!("Board đã dừng khi khởi động: {}", last_line(&log)));
            }
            if Instant::now() > deadline {
                let _ = child.kill().await;
                return Err("Board khởi động quá lâu.".to_owned());
            }
            sleep(LOOK_EVERY).await;
        }
    }

    /// Without a console of its own and tied to nothing here, so it goes on when the app is gone.
    fn spawn(&self, engine: &Engine, log: &Path) -> io::Result<Child> {
        fs::create_dir_all(self.dir())?;
        let out = File::create(log)?;
        let mut command = Command::new(&engine.program);
        command
            .args(["--engine", "rust", "--hide-token"])
            .args(&engine.args)
            .env(CLI_JS_ENV, engine.dist.join("cli.js"))
            .env(HOME_ENV, &self.home)
            .current_dir(&self.home)
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out);
        if let Some(port) = free(self.settings.port) {
            command.args(["--port", &port.to_string()]);
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
            };
            command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        }
        command.spawn()
    }

    fn note(&self, child: &Child) {
        let started = child
            .id()
            .and_then(|pid| Some((pid, start_time(pid)?)))
            .and_then(|(pid, start_time_ms)| serde_json::to_vec(&Note { pid, start_time_ms }).ok());
        let written = started.map(|note| fs::write(self.dir().join(NOTE), note));
        if !matches!(written, Some(Ok(()))) {
            eprintln!("[Orchestra] cannot note the Board that was started");
        }
    }
}

fn start_time(pid: u32) -> Option<u64> {
    match NativeOs.probe(pid) {
        ProbeResult::Running(identity) => identity.start_time_ms,
        ProbeResult::Absent | ProbeResult::Unknown(_) => None,
    }
}

/// The wanted port, unless it is 0 or something has it; the engine then takes any.
fn free(wanted: u16) -> Option<u16> {
    (wanted != 0 && TcpListener::bind((Ipv4Addr::LOCALHOST, wanted)).is_ok()).then_some(wanted)
}

fn authority(config: &ServerConfig) -> String {
    let host = config
        .standalone
        .as_ref()
        .map(|access| access.host.as_str());
    let host = host
        .filter(|host| !host.is_empty() && !auth::WILDCARD_HOSTNAMES.contains(host))
        .unwrap_or("127.0.0.1");
    if host.contains(':') && !host.starts_with('[') {
        return format!("[{host}]:{}", config.port);
    }
    format!("{host}:{}", config.port)
}

/// Its health route, with its own pid: another program may have the port by now.
async fn answers(target: &Target) -> bool {
    let ask = async {
        let mut stream = TcpStream::connect(&target.authority).await?;
        let request = format!(
            "GET /api/health HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            target.authority
        );
        stream.write_all(request.as_bytes()).await?;
        let mut answer = String::new();
        stream
            .take(HEALTH_BYTES)
            .read_to_string(&mut answer)
            .await?;
        io::Result::Ok(answer)
    };
    let Ok(Ok(answer)) = timeout(HEALTH_WITHIN, ask).await else {
        return false;
    };
    let body = answer.split_once("\r\n\r\n").map(|(_, body)| body);
    body.and_then(|body| serde_json::from_str::<Value>(body).ok())
        .is_some_and(|health| health["pid"] == target.pid)
}

fn last_line(log: &Path) -> String {
    let text = fs::read(log).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let line = text.lines().rfind(|line| !line.trim().is_empty());
    auth::redact_token_query(line.unwrap_or("không rõ lý do"))
}