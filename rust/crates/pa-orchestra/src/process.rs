//! One Claude Code process: its command line, its streams and its end.
//!
//! The process and all it starts sit in one tree that dies with the handle, so nothing outlives a
//! stop, the end of the process, or the app.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_os::tree::{self, Spawned};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::git::{self, Worktree};
use crate::lines::read_lines;
use crate::omp::{self, Translator};
use crate::screen::{self, Follower, Screens, Start};
use crate::{permission, prompt, store};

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

const NO_WORKTREE: &str = "Không tạo được thư mục làm việc riêng cho thợ này";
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

/// Logins that would win over the one in a chosen account's folder.
const LOGIN_VARIABLES: [&str; 3] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

/// The omp program and the arguments that come before its own.
#[derive(Debug, Clone)]
pub struct OmpProgram {
    /// The executable.
    pub program: OsString,
    /// What comes before the arguments of this app.
    pub args: Vec<String>,
}

/// Which command line.
#[derive(Debug)]
pub enum Program {
    Claude {
        program: OsString,
        /// The config folder of the chosen account.
        account: Option<String>,
    },
    Omp {
        omp: OmpProgram,
        /// Where the gate extension is written.
        gate: PathBuf,
    },
}

/// What to start.
#[derive(Debug)]
pub struct Launch {
    pub program: Program,
    pub folder: PathBuf,
    /// The conversation to continue; `None` opens a new one.
    pub resume: Option<String>,
    /// Without it, the program's own.
    pub model: Option<String>,
    pub extra_args: Vec<String>,
    /// The only tool servers to start; without it, every server of the user.
    pub tools: Option<Vec<String>>,
    /// What Claude Code is told on top of its own instructions.
    pub prompt: String,
    /// What the user forbids and what was noted: for either engine, after its instructions.
    pub added: String,
    /// The worktree to make or bring up to date before the start.
    pub worktree: Option<Worktree>,
    /// Tools it does not get at all.
    pub denied: Option<&'static str>,
    /// Start with [`NARROW_FLAGS`], and these variables.
    pub narrow: Option<Vec<(String, String)>>,
    /// The user wants to be asked; else a terminal starts with full rights.
    pub asks: bool,
    /// What the user does goes before it: a worker's builds and tests take all there is.
    pub gives_way: bool,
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

    /// The same in a terminal of the app, where the user sees it and types too. `home` is where
    /// this Claude Code writes its files.
    pub fn on_screen(
        generation: u64,
        launch: Launch,
        (screens, conductor, words): (Arc<dyn Screens>, String, PathBuf),
        home: PathBuf,
        previous: Option<JoinHandle<()>>,
        on_event: impl Fn(Event<'_>) + Send + Sync + 'static,
    ) -> Self {
        let (stdin, lines) = mpsc::channel(STDIN_QUEUE);
        let (kill, mut killed) = oneshot::channel();
        let task = tokio::spawn(async move {
            if !turn_comes(previous, &mut killed).await {
                return;
            }
            if let Err(reason) = prepare(&launch).await {
                return on_event(Event::Exited(&reason));
            }
            let folder = launch.folder.to_string_lossy().into_owned();
            let settings = home.join("settings.json");
            let accepted = launch.narrow.is_some()
                && tokio::fs::read(settings)
                    .await
                    .is_ok_and(|text| accepts_full_rights(&text));
            let follower = Follower::new(home, folder.clone(), launch.resume.is_some());
            let gives_way = launch.gives_way;
            let told = format!("{}{}", launch.prompt, launch.added);
            let start = put_words(&words, told)
                .await
                .and_then(|path| screen_start(launch, folder, accepted, &path));
            let start = match start {
                Ok(start) => start,
                Err(error) => return on_event(Event::Exited(&error.to_string())),
            };
            match screens.open(&conductor, start).await {
                Ok(screen) => {
                    if gives_way {
                        pa_os::load::give_way(screen.pid());
                    }
                    screen::follow(screen, follower, lines, killed, on_event).await;
                }
                Err(reason) => on_event(Event::Exited(&reason)),
            }
        });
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

/// Other programs' handles that must not reach an omp started here, nor a terminal.
const BOARD_VARIABLES: [&str; 2] = ["HERDR_", "PIXEL_AGENTS_RPC"];

/// Waits for the end of the process before; whether this one is still wanted then.
async fn turn_comes(previous: Option<JoinHandle<()>>, killed: &mut oneshot::Receiver<()>) -> bool {
    if let Some(previous) = previous {
        let _ = tokio::time::timeout(PREVIOUS, previous).await;
    }
    matches!(killed.try_recv(), Err(oneshot::error::TryRecvError::Empty))
}

/// Takes the instructions from a file.
const WORDS_FILE: &str = "--append-system-prompt-file";
/// Of the user's settings; it cannot run in a terminal that is given a login.
const CODE_MODE: &str = "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE";
/// The user's word to Claude Code that they know what a terminal with full rights is.
const FULL_RIGHTS_KNOWN: &str = "skipDangerousModePermissionPrompt";

fn accepts_full_rights(settings: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(settings)
        .is_ok_and(|settings| settings[FULL_RIGHTS_KNOWN] == true)
}

/// Writes what a program is told where it reads it; returns the path for its command line.
async fn put_words(file: &Path, told: String) -> io::Result<String> {
    let path = file.to_path_buf();
    let put = tokio::task::spawn_blocking(move || store::put(&path, &told));
    put.await.map_err(io::Error::other).flatten()?;
    Ok(file.to_string_lossy().into_owned())
}

/// Claude Code as the user starts it, with the app's rules. `accepted`: a start that leaves the
/// user's settings out still knows they accepted full rights, or it would ask at every opening.
/// `words`: the file that holds what it is told, for a command line may not be as long as that is.
fn screen_start(launch: Launch, folder: String, accepted: bool, words: &str) -> io::Result<Start> {
    let Program::Claude { program, account } = launch.program else {
        return Err(io::Error::other(NO_PROGRAM));
    };
    let resume = launch.resume.as_deref();
    let mut denied: Vec<&str> = launch
        .denied
        .iter()
        .flat_map(|names| names.split(','))
        .collect();
    // The app would know nothing of a subagent started there: its workers are the way.
    for starts in ["Agent", "Task"] {
        if !denied.contains(&starts) {
            denied.push(starts);
        }
    }
    let denied = denied.join(",");
    let tools = launch.tools.as_deref();
    let mut settings = guard_settings(launch.asks);
    // It would start itself again without it, as a child whose files the app does not follow.
    settings["env"] = json!({ CODE_MODE: "0" });
    if accepted {
        settings[FULL_RIGHTS_KNOWN] = json!(true);
    }
    let mut args = shared_arguments(
        resume,
        tools,
        [WORDS_FILE, words],
        Some(&denied),
        launch.asks,
        settings,
    )?;
    args.extend(launch.extra_args);
    if launch.narrow.is_some() {
        args.extend(NARROW_FLAGS.map(str::to_owned));
    }
    if let Some(model) = launch.model {
        args.extend(["--model".to_owned(), model]);
    }
    let mut program = PathBuf::from(program);
    if program.extension().is_none() {
        program.set_extension(std::env::consts::EXE_EXTENSION);
    }
    let mut env = launch.narrow.unwrap_or_default();
    if let Some(home) = account {
        env.push(("CLAUDE_CONFIG_DIR".to_owned(), home));
        env.extend(LOGIN_VARIABLES.map(|name| (name.to_owned(), String::new())));
    }
    Ok(Start {
        program: program.to_string_lossy().into_owned(),
        args,
        folder,
        env,
    })
}

async fn run(
    launch: Launch,
    previous: Option<JoinHandle<()>>,
    lines: mpsc::Receiver<String>,
    mut killed: oneshot::Receiver<()>,
    on_event: impl Fn(Event<'_>) + Send + Sync,
) {
    if !turn_comes(previous, &mut killed).await {
        return;
    }
    let omp = matches!(launch.program, Program::Omp { .. });
    let omp = omp.then(|| Mutex::new(Translator::default()));
    let mut spawned = match spawn(launch).await {
        Ok(spawned) => spawned,
        Err(reason) => return on_event(Event::Exited(&reason)),
    };
    let tree = spawned.tree.clone();
    let last_words = tokio::select! {
        words = follow(&mut spawned, lines, omp.as_ref(), &on_event) => Some(words),
        _ = &mut killed => None,
    };
    // Also after a normal end: what the process left running belongs to nobody.
    tree.kill();
    let _ = spawned.child.wait().await;
    if let Some(words) = last_words {
        on_event(Event::Exited(&words));
    }
}

/// Sees to the folder it is to run in.
async fn prepare(launch: &Launch) -> Result<(), String> {
    if let Some(tree) = &launch.worktree
        && !git::prepare_worktree(tree, &launch.folder).await
    {
        return Err(NO_WORKTREE.to_owned());
    }
    if !tokio::fs::metadata(&launch.folder)
        .await
        .is_ok_and(|m| m.is_dir())
    {
        return Err(NO_FOLDER.to_owned());
    }
    Ok(())
}

async fn spawn(launch: Launch) -> Result<Spawned, String> {
    prepare(&launch).await?;
    let mut command = command_line(&launch).await?;
    command.current_dir(&launch.folder);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(is_session_variable) {
            command.env_remove(name);
        }
    }
    let spawned = tree::spawn_with_app(command).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => NO_PROGRAM.to_owned(),
        _ => error.to_string(),
    })?;
    if let (true, Some(pid)) = (launch.gives_way, spawned.child.id()) {
        pa_os::load::give_way(pid);
    }
    Ok(spawned)
}

async fn command_line(launch: &Launch) -> Result<Command, String> {
    let resume = launch.resume.as_deref();
    match &launch.program {
        Program::Claude { program, account } => {
            let mut command = Command::new(program);
            let tools = launch.tools.as_deref();
            let args = {
                let prompt = format!("{}{}", launch.prompt, launch.added);
                arguments(resume, tools, &prompt, launch.denied)
            };
            let args = args.map_err(|error| error.to_string())?;
            command.args(args).args(&launch.extra_args);
            if let Some(variables) = &launch.narrow {
                command.args(NARROW_FLAGS).envs(variables.iter().cloned());
            }
            if let Some(model) = &launch.model {
                command.args(["--model", model]);
            }
            if let Some(folder) = account {
                command.env("CLAUDE_CONFIG_DIR", folder);
                for login in LOGIN_VARIABLES {
                    command.env_remove(login);
                }
            }
            Ok(command)
        }
        Program::Omp { omp, gate } => {
            let settings = gate.with_extension("yml");
            let files = [
                (gate.clone(), omp::GATE),
                (settings.clone(), omp::GATE_SETTINGS),
            ];
            let put = move || {
                files
                    .iter()
                    .try_for_each(|(path, text)| store::put(path, text))
            };
            let put = tokio::task::spawn_blocking(put).await;
            let put = put.map_err(io::Error::other).flatten();
            put.map_err(|error| error.to_string())?;
            let mut command = Command::new(&omp.program);
            command
                .args(&omp.args)
                .args(["--mode", "rpc-ui", "--no-title", "-e"])
                .arg(gate)
                .arg("--config")
                .arg(settings)
                .arg("--append-system-prompt")
                .arg(format!("{}{}", prompt::CONDUCTOR_OMP, launch.added));
            if let Some(session) = resume {
                command.args(["--resume", session]);
            }
            if let Some(model) = &launch.model {
                command.args(["--model", model]);
            }
            for (name, _) in std::env::vars_os() {
                if name.to_str().is_some_and(is_board_variable) {
                    command.env_remove(name);
                }
            }
            Ok(command)
        }
    }
}

fn is_board_variable(name: &str) -> bool {
    BOARD_VARIABLES.iter().any(|known| name.starts_with(known))
}

/// Whether a variable ties a program started here to the Claude Code session or the Board that
/// this app may have been started from.
#[must_use]
pub fn is_parents_variable(name: &str) -> bool {
    is_session_variable(name) || is_board_variable(name)
}

fn is_session_variable(name: &str) -> bool {
    let matches = |known: &str| name == known || (known.ends_with('_') && name.starts_with(known));
    SESSION_VARIABLES.iter().any(|known| matches(known))
}

/// Leaves the user's own settings out of a start, and with them their hooks. Their skills come back
/// by an argument of their own. Only with [`guard_settings`], which keeps what must be asked and
/// what is never done.
pub const NARROW_FLAGS: [&str; 2] = ["--setting-sources", "project,local"];

/// The app's own settings of every Claude Code it starts; without `asks`, of a terminal with full
/// rights.
#[must_use]
pub fn guard_settings(asks: bool) -> serde_json::Value {
    let ask = if asks {
        permission::ask_rules()
    } else {
        permission::few_ask_rules()
    };
    json!({
        "permissions": { "ask": ask, "deny": permission::deny_rules() },
        // A subagent's worktree starts from what is checked out, not from the remote's main.
        "worktree": { "baseRef": "head" },
    })
}

/// The command line of a hidden program: `shared_arguments`, spoken to over its streams.
fn arguments(
    resume: Option<&str>,
    tools: Option<&[String]>,
    prompt: &str,
    denied: Option<&str>,
) -> io::Result<Vec<String>> {
    let streams = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--forward-subagent-text",
        "--permission-prompt-tool",
        "stdio",
    ];
    let mut args: Vec<String> = streams.map(str::to_owned).into();
    let settings = guard_settings(true);
    args.extend(shared_arguments(
        resume,
        tools,
        ["--append-system-prompt", prompt],
        denied,
        true,
        settings,
    )?);
    Ok(args)
}

/// What every start is given. The permission mode is always given: the user's settings may default
/// to one that never asks. Only a terminal of a user who is not to be asked gets that one: behind
/// the streams the app itself answers. The user's settings and hooks stay on.
fn shared_arguments(
    resume: Option<&str>,
    tools: Option<&[String]>,
    told: [&str; 2],
    denied: Option<&str>,
    asks: bool,
    mut settings: serde_json::Value,
) -> io::Result<Vec<String>> {
    // With none ticked, no server of the user starts at all; else only the ticked names and the
    // app's own message box.
    let ticked = tools.filter(|names| !names.is_empty());
    if let Some(names) = ticked {
        let named = names.iter().map(String::as_str).chain(["board"]);
        let allowed: Vec<_> = named.map(|name| json!({ "serverName": name })).collect();
        settings["allowedMcpServers"] = json!(allowed);
    }
    let settings = settings.to_string();
    let (flag, session) = match resume {
        Some(session) => ("--resume", session.to_owned()),
        None => ("--session-id", pa_os::system::random_uuid()?),
    };
    let args = [
        "--permission-mode",
        if asks { "default" } else { "bypassPermissions" },
        "--settings",
        &settings,
        told[0],
        told[1],
        // Else a session taken up again keeps the words of its first start: what the user forbade
        // or a notebook learned since would never reach it.
        "--system-prompt-snapshot",
        "off",
        flag,
        &session,
    ];
    let strict = tools.is_some_and(<[String]>::is_empty);
    let strict = strict.then_some("--strict-mcp-config");
    let denied = denied.map(|tools| ["--disallowed-tools", tools]);
    let denied = denied.into_iter().flatten();
    let args = args.iter().copied().chain(strict).chain(denied);
    Ok(args.map(str::to_owned).collect())
}

/// Feeds and reads the process until it ends; returns its last words.
async fn follow(
    spawned: &mut Spawned,
    lines: mpsc::Receiver<String>,
    omp: Option<&Mutex<Translator>>,
    on_event: &(impl Fn(Event<'_>) + Send + Sync),
) -> String {
    let child = &mut spawned.child;
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return String::new();
    };
    let mut last_words = String::new();
    // What this module itself says to the process: omp needs answers the machine never sees.
    let (own, frames) = mpsc::unbounded_channel();
    if omp.is_some() {
        for frame in Translator::start() {
            let _ = own.send(frame);
        }
    }
    let read = |line: &[u8]| {
        let Some(translator) = omp else {
            return on_event(Event::Line(line));
        };
        let turned = lock(translator).turn_in(line);
        for frame in turned.replies {
            let _ = own.send(frame);
        }
        for event in turned.events {
            on_event(Event::Line(event.to_string().as_bytes()));
        }
    };
    let reading = async {
        let words = |line: &[u8]| last_words = String::from_utf8_lossy(line).into_owned();
        tokio::join!(
            read_lines(stdout, MAX_LINE_BYTES, read),
            read_lines(stderr, MAX_STDERR_LINE_BYTES, words),
        );
    };
    let ended = async {
        // The end of the writing closes stdin; the end of the process ends the writing.
        tokio::select! {
            status = child.wait() => return status,
            () = write_lines(stdin, lines, frames, omp) => {}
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

async fn write_lines(
    mut stdin: ChildStdin,
    mut lines: mpsc::Receiver<String>,
    mut frames: mpsc::UnboundedReceiver<String>,
    omp: Option<&Mutex<Translator>>,
) {
    loop {
        let line = tokio::select! {
            biased;
            Some(frame) = frames.recv() => Some(frame),
            line = lines.recv() => {
                let Some(line) = line else { return };
                match omp {
                    Some(translator) => lock(translator).turn_out(line),
                    None => Some(line),
                }
            }
        };
        let Some(mut line) = line else { continue };
        line.push('\n');
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

fn lock(translator: &Mutex<Translator>) -> MutexGuard<'_, Translator> {
    translator.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[tokio::test]
    async fn a_chosen_model_is_named_to_either_program() {
        let gate = std::env::temp_dir().join(format!("pa-model-{}.ts", std::process::id()));
        let claude = || Program::Claude {
            program: "claude".into(),
            account: None,
        };
        let omp = || Program::Omp {
            omp: OmpProgram {
                program: "omp".into(),
                args: Vec::new(),
            },
            gate: gate.clone(),
        };
        for program in [claude(), omp(), claude(), omp()].into_iter().enumerate() {
            let (at, program) = program;
            let model = (at < 2).then(|| "sonnet".to_owned());
            let launch = Launch {
                program,
                folder: PathBuf::new(),
                resume: None,
                model,
                extra_args: Vec::new(),
                tools: None,
                prompt: String::new(),
                added: String::new(),
                worktree: None,
                denied: None,
                narrow: None,
                asks: true,
                gives_way: false,
            };
            let command = command_line(&launch)
                .await
                .unwrap_or_else(|why| panic!("{why}"));
            let args: Vec<_> = command.as_std().get_args().collect();
            let named = args.windows(2).any(|pair| pair == ["--model", "sonnet"]);
            assert_eq!(named, at < 2, "{args:?}");
            assert_eq!(args.contains(&"--model".as_ref()), at < 2);
        }
        for file in [gate.with_extension("yml"), gate] {
            let _ = std::fs::remove_file(file);
        }
    }

    #[tokio::test]
    async fn a_chosen_account_is_not_overruled_by_an_inherited_login() {
        for (account, removed) in [(None, 0), (Some("C:/work-login".to_owned()), 3)] {
            let launch = Launch {
                program: Program::Claude {
                    program: "claude".into(),
                    account,
                },
                folder: PathBuf::new(),
                resume: None,
                model: None,
                extra_args: Vec::new(),
                tools: None,
                prompt: String::new(),
                added: String::new(),
                worktree: None,
                denied: None,
                narrow: None,
                asks: true,
                gives_way: false,
            };
            let command = command_line(&launch)
                .await
                .unwrap_or_else(|why| panic!("{why}"));
            let gone = |name: &str| {
                let mut all = command.as_std().get_envs();
                all.any(|(key, value)| key == name && value.is_none())
            };
            let logins = [
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
            ];
            let count = logins.into_iter().filter(|name| gone(name)).count();
            assert_eq!(count, removed, "{launch:?}");
        }
    }

    #[test]
    fn a_start_in_a_terminal_keeps_the_rules_and_is_no_hidden_one() {
        for asks in [true, false] {
            starts_in_a_terminal(asks);
        }
    }

    fn starts_in_a_terminal(asks: bool) {
        let launch = Launch {
            program: Program::Claude {
                program: "claude".into(),
                account: Some("C:/work-login".to_owned()),
            },
            folder: PathBuf::new(),
            resume: Some("s1".to_owned()),
            model: Some("opus".to_owned()),
            extra_args: Vec::new(),
            tools: Some(Vec::new()),
            prompt: "Bạn là Tổng".to_owned(),
            added: String::new(),
            worktree: None,
            denied: Some("Bash,Edit"),
            narrow: None,
            asks,
            gives_way: false,
        };
        let start = screen_start(launch, "C:/w".to_owned(), false, "C:/app/words-o1.md")
            .unwrap_or_else(|why| panic!("{why}"));
        // A terminal looks for exactly this name on the PATH.
        let named = format!("claude{}", std::env::consts::EXE_SUFFIX);
        assert_eq!(start.program, named);
        let has = |pair: [&str; 2]| start.args.windows(2).any(|two| two == pair);
        let mode = if asks { "default" } else { "bypassPermissions" };
        assert!(has(["--permission-mode", mode]) && has(["--resume", "s1"]));
        // The app would know nothing of a subagent started there.
        assert!(has(["--disallowed-tools", "Bash,Edit,Agent,Task"]) && has(["--model", "opus"]));
        // TC-SCREEN-33: Windows takes no command line above 32,767 characters, and notes grow.
        assert!(has(["--append-system-prompt-file", "C:/app/words-o1.md"]));
        assert!(!start.args.iter().any(|arg| arg.contains("Bạn là Tổng")));
        let at = start.args.iter().position(|arg| arg == "--settings");
        let given: Value =
            serde_json::from_str(&start.args[at.unwrap_or(0) + 1]).unwrap_or_default();
        // TC-SCREEN-31: else it starts itself again as a child, and the app follows the wrong one.
        assert_eq!(given["env"][CODE_MODE], "0");
        let (given, all) = (&given["permissions"], &guard_settings(true)["permissions"]);
        assert_eq!(given["deny"], all["deny"]);
        assert_eq!(given["ask"] == all["ask"], asks);
        let push = given["ask"].as_array().map_or(&[][..], Vec::as_slice);
        assert!(push.iter().any(|rule| {
            rule.as_str()
                .is_some_and(|r| r.starts_with("Bash(git push"))
        }));
        for hidden in ["-p", "stream-json", "--permission-prompt-tool"] {
            assert!(!start.args.iter().any(|arg| arg == hidden), "{hidden}");
        }
        assert!(
            start
                .env
                .contains(&("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), String::new()))
        );
    }

    /// Its own settings and skills stay out, what is asked and refused stays in.
    #[test]
    fn a_workers_terminal_starts_as_narrow_as_its_hidden_program() {
        for accepted in [true, false] {
            let launch = Launch {
                program: Program::Claude {
                    program: "claude".into(),
                    account: None,
                },
                folder: PathBuf::new(),
                resume: None,
                model: None,
                extra_args: Vec::new(),
                tools: Some(Vec::new()),
                prompt: String::new(),
                added: String::new(),
                worktree: None,
                denied: Some("Agent,Task,Edit"),
                narrow: Some(vec![("GIT".to_owned(), "b".to_owned())]),
                asks: false,
                gives_way: false,
            };
            let start = screen_start(launch, "/w".to_owned(), accepted, "/app/words-o1.md")
                .unwrap_or_else(|why| panic!("{why}"));
            assert!(start.args.windows(2).any(|flags| flags == NARROW_FLAGS));
            let has = |pair: [&str; 2]| start.args.windows(2).any(|two| two == pair);
            assert!(has(["--disallowed-tools", "Agent,Task,Edit"]));
            assert_eq!(start.env, [("GIT".to_owned(), "b".to_owned())]);
            let at = start.args.iter().position(|arg| arg == "--settings");
            let given: Value =
                serde_json::from_str(&start.args[at.unwrap_or(0) + 1]).unwrap_or_default();
            let rules = &guard_settings(false)["permissions"];
            assert_eq!(&given["permissions"], rules);
            assert_eq!(given[FULL_RIGHTS_KNOWN] == true, accepted);
        }
        let known = format!("{{\"{FULL_RIGHTS_KNOWN}\": true}}");
        assert!(accepts_full_rights(known.as_bytes()));
        assert!(!accepts_full_rights(b"{}") && !accepts_full_rights(b"x"));
    }

    #[test]
    fn a_lean_start_names_only_the_ticked_servers() {
        let args = |tools: Option<&[String]>| {
            let args = arguments(None, tools, prompt::CONDUCTOR, None)
                .unwrap_or_else(|why| panic!("{why}"));
            let at = args.iter().position(|arg| arg == "--settings").unwrap_or(0);
            let settings: Value = serde_json::from_str(&args[at + 1]).unwrap_or_default();
            let strict = args.iter().any(|arg| arg == "--strict-mcp-config");
            (strict, settings["allowedMcpServers"].clone())
        };
        assert_eq!(args(None), (false, Value::Null));
        assert_eq!(args(Some(&[])), (true, Value::Null));
        assert_eq!(
            args(Some(&["codegraph".to_owned()])),
            (
                false,
                json!([{ "serverName": "codegraph" }, { "serverName": "board" }])
            )
        );
    }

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
