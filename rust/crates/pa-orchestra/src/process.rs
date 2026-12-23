//! One Claude Code process: its command line, its streams and its end.
//!
//! The process and all it starts sit in one tree that dies with the handle, so nothing outlives a
//! stop, the end of the process, or the app.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use pa_os::tree::{self, Spawned};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::lines::read_lines;
use crate::{permission, prompt};

/// Longest stdout line read; a longer one is dropped.
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_STDERR_LINE_BYTES: usize = 16 * 1024;
const MAX_LAST_WORDS_CHARS: usize = 300;
/// Lines that wait for a process that does not read its stdin.
const STDIN_QUEUE: usize = 256;
/// How long output may still come once the process ended: a child it left can hold the pipe forever.
const DRAIN: Duration = Duration::from_secs(1);
/// How long a new process waits for the end of the one before it.
const PREVIOUS: Duration = Duration::from_secs(10);

const NO_FOLDER: &str = "Không thấy thư mục dự án";
const NO_PROGRAM: &str = "Không tìm thấy Claude Code trên máy";

/// Variables a Claude Code session sets for its children. They would make the new process think it
/// belongs to that session. The user's own settings (a proxy, a model, Git Bash's place) stay.
const SESSION_VARIABLES: [&str; 13] = [
    "CLAUDECODE",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE",
    "CLAUDE_CODE_SESSION_",
    "CLAUDE_CODE_PARENT_",
    "CLAUDE_CODE_CHILD_",
    "CLAUDE_CODE_MESSAGING_",
    "CLAUDE_CODE_STARTER_",
    "CLAUDE_CODE_REMOTE",
];

/// What to start.
#[derive(Debug)]
pub struct Launch {
    pub program: OsString,
    pub folder: PathBuf,
    /// The conversation to continue; `None` opens a new one.
    pub resume: Option<String>,
    pub extra_args: Vec<String>,
}

/// What a process tells.
#[derive(Debug)]
pub enum Event<'a> {
    Line(&'a [u8]),
    /// It ended, or never started; with its last words. Never told after a kill.
    Exited(&'a str),
}

/// A started process.
#[derive(Debug)]
pub struct Handle {
    pub generation: u64,
    stdin: Option<mpsc::Sender<String>>,
    /// Dropped to kill the tree.
    kill: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl Handle {
    /// Starts a process once `previous` has ended.
    pub fn start(
        generation: u64,
        launch: Launch,
        previous: Option<JoinHandle<()>>,
        on_event: impl Fn(Event<'_>) + Send + Sync + 'static,
    ) -> Self {
        let (stdin, lines) = mpsc::channel(STDIN_QUEUE);
        let (kill, killed) = oneshot::channel();
        let task = tokio::spawn(run(launch, previous, lines, killed, on_event));
        Self {
            generation,
            stdin: Some(stdin),
            kill: Some(kill),
            task,
        }
    }

    /// Queues a line for stdin. A process that lets the queue fill up is stuck and gets killed;
    /// returns false then.
    pub fn write(&mut self, line: String) -> bool {
        let Some(stdin) = &self.stdin else {
            return true;
        };
        // Closed: the process is ending, its end is told on its own.
        !matches!(
            stdin.try_send(line),
            Err(mpsc::error::TrySendError::Full(_))
        )
    }

    /// Closes stdin after what is queued.
    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Stops the tree. The task ends once the process is gone.
    pub fn kill(&mut self) {
        self.kill = None;
        self.stdin = None;
    }

    /// The task, done when the process is gone.
    pub fn into_task(mut self) -> JoinHandle<()> {
        self.kill();
        self.task
    }
}

async fn run(
    launch: Launch,
    previous: Option<JoinHandle<()>>,
    lines: mpsc::Receiver<String>,
    mut killed: oneshot::Receiver<()>,
    on_event: impl Fn(Event<'_>) + Send + Sync,
) {
    if let Some(previous) = previous {
        let _ = tokio::time::timeout(PREVIOUS, previous).await;
    }
    if !matches!(killed.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
        return;
    }
    let mut spawned = match spawn(launch).await {
        Ok(spawned) => spawned,
        Err(reason) => return on_event(Event::Exited(&reason)),
    };
    let tree = spawned.tree.clone();
    let last_words = tokio::select! {
        words = follow(&mut spawned, lines, &on_event) => Some(words),
        _ = &mut killed => None,
    };
    // Also after a normal end: what the process left running belongs to nobody.
    tree.kill();
    let _ = spawned.child.wait().await;
    if let Some(words) = last_words {
        on_event(Event::Exited(&words));
    }
}

async fn spawn(launch: Launch) -> Result<Spawned, String> {
    if !tokio::fs::metadata(&launch.folder)
        .await
        .is_ok_and(|m| m.is_dir())
    {
        return Err(NO_FOLDER.to_owned());
    }
    let args = arguments(launch.resume.as_deref()).map_err(|error| error.to_string())?;
    let mut command = Command::new(&launch.program);
    command
        .args(args)
        .args(launch.extra_args)
        .current_dir(launch.folder);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(is_session_variable) {
            command.env_remove(name);
        }
    }
    tree::spawn_command(command).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => NO_PROGRAM.to_owned(),
        _ => error.to_string(),
    })
}

fn is_session_variable(name: &str) -> bool {
    let matches = |known: &str| name == known || (known.ends_with('_') && name.starts_with(known));
    SESSION_VARIABLES.iter().any(|known| matches(known))
}

/// The command line. The permission mode is always given: the user's settings may default to one
/// that never asks. The user's settings and hooks stay on.
fn arguments(resume: Option<&str>) -> io::Result<Vec<String>> {
    let settings = json!({
        "permissions": { "ask": permission::ask_rules() },
        // A subagent's worktree starts from what is checked out, not from the remote's main.
        "worktree": { "baseRef": "head" },
    })
    .to_string();
    let (flag, session) = match resume {
        Some(session) => ("--resume", session.to_owned()),
        None => ("--session-id", pa_os::system::random_uuid()?),
    };
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--forward-subagent-text",
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        "default",
        "--settings",
        &settings,
        "--append-system-prompt",
        prompt::CONDUCTOR,
        flag,
        &session,
    ];
    Ok(args.iter().map(|arg| (*arg).to_owned()).collect())
}

/// Feeds and reads the process until it ends; returns its last words.
async fn follow(
    spawned: &mut Spawned,
    lines: mpsc::Receiver<String>,
    on_event: &(impl Fn(Event<'_>) + Send + Sync),
) -> String {
    let child = &mut spawned.child;
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return String::new();
    };
    let mut last_words = String::new();
    let reading = async {
        let words = |line: &[u8]| last_words = String::from_utf8_lossy(line).into_owned();
        tokio::join!(
            read_lines(stdout, MAX_LINE_BYTES, |line| on_event(Event::Line(line))),
            read_lines(stderr, MAX_STDERR_LINE_BYTES, words),
        );
    };
    let ended = async {
        // The end of the writing closes stdin; the end of the process ends the writing.
        tokio::select! {
            status = child.wait() => return status,
            () = write_lines(stdin, lines) => {}
        }
        child.wait().await
    };
    let status = {
        tokio::pin!(reading, ended);
        tokio::select! {
            status = &mut ended => {
                let _ = tokio::time::timeout(DRAIN, reading).await;
                status
            }
            () = &mut reading => ended.await,
        }
    };
    let code = status.ok().and_then(|status| status.code());
    if last_words.is_empty() && code != Some(0) {
        last_words = code.map_or_else(String::new, |code| format!("mã {code}"));
    }
    last_words.chars().take(MAX_LAST_WORDS_CHARS).collect()
}

async fn write_lines(mut stdin: ChildStdin, mut lines: mpsc::Receiver<String>) {
    while let Some(mut line) = lines.recv().await {
        line.push('\n');
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_variables_of_a_parent_session_are_removed() {
        for name in [
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_CODE_CHILD_SESSION",
            "CLAUDE_CODE_MESSAGING_TOKEN",
        ] {
            assert!(is_session_variable(name), "{name}");
        }
        for name in [
            "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_GIT_BASH_PATH",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
            "ANTHROPIC_BASE_URL",
            "PATH",
        ] {
            assert!(!is_session_variable(name), "{name}");
        }
    }
}
