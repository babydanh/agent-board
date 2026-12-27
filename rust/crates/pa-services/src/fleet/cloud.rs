//! `CloudControl` (cloudControl.ts): what the board may do to a cloud machine through the
//! `InstaBox` CLI signed in on this computer. One per Rust host process. Every name is checked
//! against a strict pattern before it reaches an argv; argv never passes a local shell.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use serde_json::{Value, json};

use super::consts::{
    ACCOUNT_CACHE, ASK_CACHE, ASK_PEEK_TIMEOUT_S, DIFF_MAX_BYTES, DIFF_NEW_FILE_BYTES,
    DIFF_NEW_FILES, FORWARD_IDLE, HISTORY_LINES, HISTORY_MAX_BYTES, LAVISH_REMOTE_PORT, PROMPT_MAX,
    PROMPT_PEEK_TIMEOUT_S, TASK_ENGINES, TASK_TIMEOUT, TERMINAL_ID_BASE, is_lavish_key, is_machine,
    is_repo_path, is_session, is_task_model, is_task_repo, is_task_slug,
};
use super::error::{CloudCode, FleetError};
use super::hub::random_uuid;
use super::instabox::{Answer, Forward, Launcher, config_homes};
use super::js::{slice_utf16, utf16_len};
use super::scripts::{
    LAVISH_DELETE_SCRIPT, PANE_PEEK_SCRIPT, PANE_PROMPTS_SCRIPT, SESSION_RESTART_SCRIPT,
    TASK_CLEAN_SCRIPT, TASK_FOLDER_SCRIPT, TASK_READY_SCRIPT, TMUX_PANES_SCRIPT, cooldown_reason,
    image_upload_script, is_image_base64, is_image_name, listed_machines, machine_names,
    parse_pane_peek, parse_pane_prompts, parse_tmux_panes,
};
use super::snapshot::js_num;
use crate::ledger::process::RunResult;
use crate::library::jsre::trim_js;

const COMMENT_MAX: usize = 4_000;
const COMMENT_SNIPPET_MAX: usize = 1_200;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// `${stdout}\n${stderr}`.trim().split('\n').`filter(Boolean).pop()`
fn last_said(answer: &Answer) -> Option<String> {
    let both = format!("{}\n{}", answer.stdout, answer.stderr);
    trim_js(&both)
        .split('\n')
        .rfind(|line| !line.is_empty())
        .map(str::to_owned)
}

/// `stdout.trim().split('\n').pop()`
fn last_line(stdout: &str) -> String {
    trim_js(stdout)
        .split('\n')
        .next_back()
        .unwrap_or_default()
        .to_owned()
}

fn ok_line(stdout: &str) -> bool {
    stdout.split('\n').any(|line| line.starts_with("OK "))
}

/// `shellQuote`.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| {
            f64::from(u32::try_from(since.as_secs()).unwrap_or(u32::MAX)) * 1000.0
                + f64::from(since.subsec_millis())
        })
}

/// A git command run on one cloud machine (`gitRunner`): argv-only words, each single-quoted.
#[derive(Clone)]
pub(crate) struct RemoteGit {
    cloud: Arc<CloudControl>,
    machine: String,
    home: PathBuf,
}

/// `GitRunOptions`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GitOptions<'a> {
    pub(crate) timeout_ms: u64,
    pub(crate) ok_codes: &'a [i64],
    pub(crate) max_bytes: usize,
}

fn refused(message: &str) -> RunResult {
    RunResult {
        ok: false,
        code: Some(1),
        stdout: String::new(),
        stderr: message.to_owned(),
        timed_out: false,
        truncated: false,
    }
}

impl RemoteGit {
    pub(crate) async fn run(
        &self,
        cwd: &str,
        argv: &[String],
        options: &GitOptions<'_>,
    ) -> RunResult {
        if !is_repo_path(cwd)
            || argv.is_empty()
            || argv.len() > 128
            || argv.iter().any(|arg| arg.contains('\0'))
            || options.timeout_ms == 0
            || options.max_bytes == 0
        {
            return refused("invalid remote git request");
        }
        let words: Vec<String> = argv.iter().map(|arg| shell_quote(arg)).collect();
        let command = format!(
            "git --no-optional-locks -C {} {}",
            shell_quote(cwd),
            words.join(" ")
        );
        if command.len() > 32_768 {
            return refused("remote git request too large");
        }
        let seconds = options.timeout_ms.div_ceil(1000).max(1).to_string();
        let answer = self
            .cloud
            .launcher
            .run(
                &args(&["exec", &self.machine, "--timeout", &seconds, "--", &command]),
                &self.home,
                None,
            )
            .await;
        let bytes = answer.stdout.as_bytes();
        let truncated = bytes.len() > options.max_bytes;
        let stdout = if truncated {
            String::from_utf8_lossy(&bytes[..options.max_bytes]).into_owned()
        } else {
            answer.stdout.clone()
        };
        let timed_out = answer.code == 124;
        RunResult {
            ok: options.ok_codes.contains(&answer.code) && !timed_out,
            code: Some(answer.code),
            stdout,
            stderr: slice_utf16(&answer.stderr, 4_096).to_owned(),
            timed_out,
            truncated,
        }
    }
}

/// A terminal spawned for `openTerminal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Opened {
    pub(crate) id: u64,
    pub(crate) serial: String,
    pub(crate) pid: Value,
}

/// Where the cloud control opens a terminal: the Rust terminal slice of the asking generation.
pub(crate) trait TerminalPort: Send + Sync {
    /// Whether the generation still holds a live terminal with this id (Node's
    /// `ptyManager.has`: a session is forgotten when it exits).
    fn has(&self, id: u64) -> futures_lite::BoxedHas;
    /// Spawns it.
    fn open(
        &self,
        id: u64,
        file: String,
        argv: Vec<String>,
        cwd: PathBuf,
        env: BTreeMap<String, String>,
    ) -> futures_lite::BoxedOpen;
    /// Announces it to Node (`terminal.opened`), before the reply that names it.
    fn announce(&self, opened: &Opened) -> futures_lite::BoxedAnnounce;
    /// Ends a terminal Node never heard of.
    fn dispose(&self, opened: &Opened) -> pa_rpc::BoxFuture<()>;
}

/// Boxed futures of [`TerminalPort`].
pub(crate) mod futures_lite {
    use super::{FleetError, Opened};
    pub(crate) type BoxedHas = pa_rpc::BoxFuture<bool>;
    pub(crate) type BoxedOpen = pa_rpc::BoxFuture<Result<Opened, FleetError>>;
    pub(crate) type BoxedAnnounce = pa_rpc::BoxFuture<Result<(), FleetError>>;
}

struct ForwardEntry {
    forward: Forward,
    stamp: u64,
    idle: Option<tokio::task::AbortHandle>,
}

/// `CloudControl`.
pub(crate) struct CloudControl {
    home: PathBuf,
    launcher: Launcher,
    accounts: Mutex<Option<(Instant, HashMap<String, PathBuf>)>>,
    terminal_ids: Mutex<HashMap<String, u64>>,
    next_terminal_id: AtomicU64,
    forwards: Mutex<HashMap<String, ForwardEntry>>,
    stamps: AtomicU64,
    fallback: Mutex<Option<(Instant, Arc<Value>)>>,
    /// Held by the caller that lists the accounts, and by the one that reads every machine's tmux.
    listing: tokio::sync::Mutex<()>,
    reading: tokio::sync::Mutex<()>,
}

impl CloudControl {
    pub(crate) fn new(home: PathBuf, launcher: Launcher) -> Self {
        Self {
            home,
            launcher,
            accounts: Mutex::new(None),
            terminal_ids: Mutex::new(HashMap::new()),
            next_terminal_id: AtomicU64::new(TERMINAL_ID_BASE),
            forwards: Mutex::new(HashMap::new()),
            stamps: AtomicU64::new(0),
            fallback: Mutex::new(None),
            listing: tokio::sync::Mutex::default(),
            reading: tokio::sync::Mutex::default(),
        }
    }

    async fn run(&self, argv: &[&str], home: &Path, input: Option<&str>) -> Answer {
        self.launcher.run(&args(argv), home, input).await
    }

    /// `#accountFor`: the account home whose `instabox ls` lists `machine` (cached 10 min).
    /// Callers that come while a listing runs wait for it and take its answer.
    async fn account_for(&self, machine: &str) -> Result<PathBuf, FleetError> {
        let asked = Instant::now();
        let answered = || {
            lock(&self.accounts).as_ref().is_some_and(|(at, by)| {
                *at > asked || (at.elapsed() < ACCOUNT_CACHE && by.contains_key(machine))
            })
        };
        let mut turn = None;
        if !answered() {
            turn = Some(self.listing.lock().await);
        }
        if !answered() {
            let homes = config_homes(&self.home).await;
            let listings = futures_join(
                homes
                    .iter()
                    .map(|home| self.run(&["ls", "--json"], home, None)),
            )
            .await;
            let mut by_machine = HashMap::new();
            for (home, listing) in homes.iter().zip(&listings) {
                for name in machine_names(&listing.stdout) {
                    by_machine.entry(name).or_insert_with(|| home.clone());
                }
            }
            *lock(&self.accounts) = Some((Instant::now(), by_machine));
        }
        drop(turn);
        lock(&self.accounts)
            .as_ref()
            .and_then(|(_, by)| by.get(machine).cloned())
            .ok_or_else(|| FleetError::cloud(CloudCode::NoMachine, machine))
    }

    async fn start_and_wake(&self, machine: &str, home: &Path) -> [Answer; 2] {
        let (start_args, wake_args) = (["start", machine], ["wake", machine]);
        let (start, wake) = tokio::join!(
            self.run(&start_args, home, None),
            self.run(&wake_args, home, None)
        );
        [start, wake]
    }

    /// `#wake`: the owning account, after start/wake; a machine in its forced rest fails here.
    async fn wake(&self, machine: &str) -> Result<PathBuf, FleetError> {
        let home = self.account_for(machine).await?;
        let answers = self.start_and_wake(machine, &home).await;
        let rest = answers.iter().find_map(|answer| {
            cooldown_reason(machine, &format!("{}\n{}", answer.stdout, answer.stderr))
        });
        match rest {
            Some(reason) => Err(FleetError::failed(reason)),
            None => Ok(home),
        }
    }

    /// `wakeMachine`: fails only when `InstaBox` accepted neither `start` nor `wake`.
    pub(crate) async fn wake_machine(&self, machine: &str) -> Result<(), FleetError> {
        if !is_machine(machine) {
            return Err(FleetError::bad_input("invalid machine"));
        }
        let home = self.account_for(machine).await?;
        let answers = self.start_and_wake(machine, &home).await;
        if answers.iter().all(|answer| answer.code != 0) {
            let joined = answers
                .iter()
                .map(|answer| format!("{}\n{}", answer.stdout, answer.stderr))
                .collect::<Vec<_>>()
                .join("\n");
            let said = trim_js(&joined)
                .split('\n')
                .rfind(|line| !line.is_empty())
                .map(str::to_owned);
            return Err(FleetError::failed(
                said.unwrap_or_else(|| "instabox start/wake failed".to_owned()),
            ));
        }
        Ok(())
    }

    /// `openTerminal`: `instabox ssh <machine> -- -tt env TERM=xterm-256color tmux attach -t <session>`.
    pub(crate) async fn open_terminal(
        &self,
        port: &dyn TerminalPort,
        machine: &str,
        session: &str,
    ) -> Result<u64, FleetError> {
        if !is_machine(machine) || !is_session(session) {
            return Err(FleetError::bad_input("invalid name"));
        }
        let home = self.wake(machine).await?;
        let key = format!("{machine}/{session}");
        let existing = lock(&self.terminal_ids).get(&key).copied();
        if let Some(id) = existing
            && port.has(id).await
        {
            return Ok(id);
        }
        let id =
            existing.unwrap_or_else(|| self.next_terminal_id.fetch_add(1, Ordering::SeqCst) + 1);
        lock(&self.terminal_ids).insert(key.clone(), id);
        let mut argv = self.launcher.args.clone();
        argv.extend(args(&[
            "ssh",
            machine,
            "--",
            "-tt",
            "env",
            "TERM=xterm-256color",
            "tmux",
            "attach",
            "-t",
            session,
        ]));
        let mut env: BTreeMap<String, String> = std::env::vars()
            .filter(|(name, _)| {
                !name.eq_ignore_ascii_case("PIXEL_AGENTS_RPC")
                    && !name.eq_ignore_ascii_case("PIXEL_AGENTS_RPC_SECRET")
            })
            .collect();
        env.insert(
            "XDG_CONFIG_HOME".to_owned(),
            home.to_string_lossy().into_owned(),
        );
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
        let forget = || {
            let mut ids = lock(&self.terminal_ids);
            if ids.get(&key) == Some(&id) {
                ids.remove(&key);
            }
        };
        let opened = match port
            .open(id, self.launcher.file.clone(), argv, self.home.clone(), env)
            .await
        {
            Ok(opened) => opened,
            Err(error) => {
                forget();
                return Err(error);
            }
        };
        // Node never heard of it: a live terminal under this id would be handed out later.
        if let Err(error) = port.announce(&opened).await {
            port.dispose(&opened).await;
            forget();
            return Err(error);
        }
        Ok(id)
    }

    /// `taskShell`: the program, arguments and variables that open a shell in the worktree of a
    /// task, over the ssh of [`Self::open_terminal`]. The caller runs it in a terminal of its own.
    pub(crate) async fn task_shell(&self, machine: &str, slug: &str) -> Result<Value, FleetError> {
        if !is_machine(machine) || !is_task_slug(slug) {
            return Err(FleetError::bad_input("invalid task"));
        }
        let home = self.wake(machine).await?;
        let answer = self
            .exec_script(machine, &home, "60", &[slug], TASK_FOLDER_SCRIPT)
            .await;
        if answer.stdout.lines().any(|line| line == "GONE") {
            return Err(FleetError::failed(
                "Worktree của việc này không còn trên máy đó",
            ));
        }
        Self::expect_ok(&answer, format!("shell exit {}", answer.code))?;
        let folder = answer.stdout.lines().find_map(|l| l.strip_prefix("OK "));
        // No double quote in it: it crosses the command line of Windows on its way.
        let line = format!(
            "cd {} && exec env TERM=xterm-256color ${{SHELL:-/bin/bash}} -l",
            shell_quote(folder.unwrap_or_default())
        );
        let (file, args) = self.launcher.shell(machine, &line);
        Ok(json!({ "file": file, "args": args,
            "env": { "XDG_CONFIG_HOME": home, "TERM": "xterm-256color" } }))
    }

    async fn exec_script(
        &self,
        machine: &str,
        home: &Path,
        timeout: &str,
        extra: &[&str],
        script: &str,
    ) -> Answer {
        let mut argv = vec![
            "exec",
            machine,
            "--timeout",
            timeout,
            "--stdin",
            "--",
            "bash",
            "-s",
            "--",
        ];
        argv.extend_from_slice(extra);
        self.run(&argv, home, Some(script)).await
    }

    fn expect_ok(answer: &Answer, fallback: String) -> Result<(), FleetError> {
        if answer.code != 0 || !ok_line(&answer.stdout) {
            return Err(FleetError::failed(last_said(answer).unwrap_or(fallback)));
        }
        Ok(())
    }

    /// `createTask`: `cloud-giao [--engine omp] [--model m] [--session|--resume id] <repo> <slug>
    /// <machine>`, the prompt on stdin.
    #[expect(clippy::too_many_arguments, reason = "one per value of the fleet call")]
    pub(crate) async fn create_task(
        &self,
        machine: &str,
        repo: &Value,
        slug: &str,
        prompt: &str,
        engine: &Value,
        model: &Value,
        session: &Value,
    ) -> Result<String, FleetError> {
        // A worker's session: `{ "id", "resume" }`; null for a part nobody comes back to.
        let session = match session["id"].as_str() {
            Some(id) if is_task_session(id) => {
                let resume = session["resume"] == true;
                Some((if resume { "--resume" } else { "--session" }, id))
            }
            None if session.is_null() => None,
            _ => return Err(FleetError::bad_input("invalid task")),
        };
        let model = match model.as_str() {
            Some(name) if is_task_model(name) => Some(name),
            None if model.is_null() => None,
            _ => return Err(FleetError::bad_input("invalid task")),
        };
        let repo = repo.as_str().filter(|repo| is_task_repo(repo));
        let engine = if engine.is_null() {
            Some("claude")
        } else {
            engine
                .as_str()
                .filter(|engine| TASK_ENGINES.contains(engine))
        };
        let (Some(repo), Some(engine)) = (repo, engine) else {
            return Err(FleetError::bad_input("invalid task"));
        };
        if !is_machine(machine)
            || !is_task_slug(slug)
            || trim_js(prompt).is_empty()
            || utf16_len(prompt) > PROMPT_MAX
        {
            return Err(FleetError::bad_input("invalid task"));
        }
        let home = self.wake(machine).await?;
        let mut argv = vec![
            "exec",
            machine,
            "--timeout",
            "300",
            "--stdin",
            "--",
            "cloud-giao",
        ];
        if engine != "claude" {
            argv.extend(["--engine", engine]);
        }
        if let Some(model) = model {
            argv.extend(["--model", model]);
        }
        if let Some((flag, id)) = session {
            argv.extend([flag, id]);
        }
        argv.extend([repo, slug, machine]);
        let answer = self
            .launcher
            .run_within(&args(&argv), &home, Some(prompt), TASK_TIMEOUT)
            .await;
        if answer.code != 0 || !ok_line(&answer.stdout) {
            let said = last_said(&answer);
            // Only an old script takes a flag for the name of a repository.
            if (engine != "claude" || session.is_some())
                && answer.code == 2
                && said
                    .as_deref()
                    .is_some_and(|said| said.starts_with("Repo phai la"))
            {
                let what = if session.is_some() {
                    "mở lại phiên"
                } else {
                    engine
                };
                return Err(FleetError::failed(format!(
                    "Máy {machine} chưa hỗ trợ {what}: cloud-giao còn bản cũ, cần đẩy bản mới (fleet/cloud-giao) lên máy bằng dong-bo-cloud"
                )));
            }
            return Err(FleetError::failed(
                said.unwrap_or_else(|| format!("cloud-giao exit {}", answer.code)),
            ));
        }
        Ok(slug.to_owned())
    }

    /// `readyTask`: what an awake machine lacks to take work of `repo`; empty when nothing.
    pub(crate) async fn ready_task(&self, machine: &str, repo: &str) -> Result<String, FleetError> {
        if !is_machine(machine) || !is_task_repo(repo) {
            return Err(FleetError::bad_input("invalid task"));
        }
        let home = self.account_for(machine).await?;
        let answer = self
            .exec_script(machine, &home, "30", &[repo], TASK_READY_SCRIPT)
            .await;
        let said = last_line(&answer.stdout);
        match said.strip_prefix("MISS ") {
            Some(missing) if answer.code == 0 => Ok(missing.to_owned()),
            _ if answer.code == 0 && said == "READY" => Ok(String::new()),
            _ => Err(FleetError::failed("the machine did not answer")),
        }
    }

    /// `doneTask`: `cloud-giao --don <slug> [<sha>]`; the machine checks and removes, or keeps all.
    /// Answers whether it is gone, why not, and its size in KB. Without `sha` only the size.
    pub(crate) async fn done_task(
        &self,
        machine: &str,
        slug: &str,
        sha: &str,
    ) -> Result<(bool, String, u64), FleetError> {
        if !is_machine(machine) || !is_task_slug(slug) || !slug.starts_with("orch-") {
            return Err(FleetError::bad_input("invalid task"));
        }
        let commit = sha.len() >= 40 && sha.chars().all(|c| c.is_ascii_hexdigit());
        if !sha.is_empty() && !commit {
            return Err(FleetError::bad_input("invalid task"));
        }
        let home = self.account_for(machine).await?;
        let mut argv = vec![
            "exec",
            machine,
            "--timeout",
            "60",
            "--",
            "cloud-giao",
            "--don",
            slug,
        ];
        if !sha.is_empty() {
            argv.push(sha);
        }
        let answer = self.run(&argv, &home, None).await;
        let said = |prefix: &str| {
            let mut lines = answer.stdout.lines();
            lines.find_map(|line| line.strip_prefix(prefix).map(str::to_owned))
        };
        let kb = said("KB ").and_then(|kb| kb.trim().parse().ok());
        match (answer.code, said("GIU ")) {
            (0, None) if ok_line(&answer.stdout) => Ok((true, String::new(), kb.unwrap_or(0))),
            (_, Some(why)) => Ok((false, why, kb.unwrap_or(0))),
            (2, None) => Ok((false, "cloud-giao còn bản cũ".to_owned(), 0)),
            _ => Err(FleetError::failed("the machine did not answer")),
        }
    }

    /// `cleanTask`.
    pub(crate) async fn clean_task(
        &self,
        machine: &str,
        slug: &str,
        push_first: bool,
    ) -> Result<(), FleetError> {
        if !is_machine(machine) || !is_task_slug(slug) {
            return Err(FleetError::bad_input("invalid task"));
        }
        let home = self.wake(machine).await?;
        let extra: &[&str] = if push_first { &[slug, "push"] } else { &[slug] };
        let answer = self
            .exec_script(machine, &home, "120", extra, TASK_CLEAN_SCRIPT)
            .await;
        Self::expect_ok(&answer, format!("clean exit {}", answer.code))
    }

    /// `uploadImage`: keeps one prompt image on the machine and returns its path there.
    pub(crate) async fn upload_image(
        &self,
        machine: &str,
        file_name: &str,
        data: &str,
    ) -> Result<String, FleetError> {
        if !is_machine(machine) || !is_image_name(file_name) || !is_image_base64(data) {
            return Err(FleetError::bad_input("invalid image"));
        }
        let home = self.wake(machine).await?;
        let answer = self
            .exec_script(
                machine,
                &home,
                "60",
                &[file_name],
                &image_upload_script(data),
            )
            .await;
        let path = answer.stdout.split('\n').find_map(|line| {
            let rest = line
                .strip_suffix('\r')
                .unwrap_or(line)
                .strip_prefix("OK ")?;
            (!rest.is_empty() && !rest.chars().any(char::is_whitespace)).then(|| rest.to_owned())
        });
        match path {
            Some(path) if answer.code == 0 => Ok(path),
            _ => Err(FleetError::failed(
                last_said(&answer).unwrap_or_else(|| format!("image upload exit {}", answer.code)),
            )),
        }
    }

    /// `restartSession`.
    pub(crate) async fn restart_session(
        &self,
        machine: &str,
        slug: &str,
    ) -> Result<(), FleetError> {
        if !is_machine(machine) || !is_task_slug(slug) {
            return Err(FleetError::bad_input("invalid session"));
        }
        let home = self.wake(machine).await?;
        let answer = self
            .exec_script(machine, &home, "90", &[slug], SESSION_RESTART_SCRIPT)
            .await;
        Self::expect_ok(&answer, format!("restart exit {}", answer.code))
    }

    /// `deleteLavish`.
    pub(crate) async fn delete_lavish(&self, machine: &str, key: &str) -> Result<(), FleetError> {
        if !is_machine(machine) || !is_lavish_key(key) {
            return Err(FleetError::bad_input("invalid lavish session"));
        }
        let home = self.wake(machine).await?;
        let answer = self
            .exec_script(machine, &home, "60", &[key], LAVISH_DELETE_SCRIPT)
            .await;
        Self::expect_ok(&answer, format!("lavish delete exit {}", answer.code))
    }

    /// `openLavish`: one port-forward per machine, closed after 30 idle minutes.
    pub(crate) async fn open_lavish(
        self: &Arc<Self>,
        machine: &str,
        key: &str,
    ) -> Result<String, FleetError> {
        if !is_machine(machine) || !is_lavish_key(key) {
            return Err(FleetError::bad_input("invalid lavish session"));
        }
        let alive = lock(&self.forwards)
            .get_mut(machine)
            .is_some_and(|entry| entry.forward.alive());
        if !alive {
            let home = self.wake(machine).await?;
            let forward = self
                .launcher
                .forward(machine, LAVISH_REMOTE_PORT, &home)
                .await?;
            let stamp = self.stamps.fetch_add(1, Ordering::SeqCst);
            let old = lock(&self.forwards).insert(
                machine.to_owned(),
                ForwardEntry {
                    forward,
                    stamp,
                    idle: None,
                },
            );
            if let Some(old) = old.and_then(|old| old.idle) {
                old.abort();
            }
        }
        let mut forwards = lock(&self.forwards);
        let Some(entry) = forwards.get_mut(machine) else {
            return Err(FleetError::failed("port-forward did not start"));
        };
        if let Some(idle) = entry.idle.take() {
            idle.abort();
        }
        let (cloud, name, stamp) = (Arc::downgrade(self), machine.to_owned(), entry.stamp);
        entry.idle = Some(
            tokio::spawn(async move {
                tokio::time::sleep(FORWARD_IDLE).await;
                if let Some(cloud) = cloud.upgrade() {
                    let mut forwards = lock(&cloud.forwards);
                    if forwards
                        .get(&name)
                        .is_some_and(|entry| entry.stamp == stamp)
                    {
                        forwards.remove(&name);
                    }
                }
            })
            .abort_handle(),
        );
        Ok(format!(
            "http://127.0.0.1:{}/session/{key}",
            entry.forward.local_port
        ))
    }

    /// `dispose`: closes every port-forward.
    pub(crate) fn dispose(&self) {
        for (_, entry) in lock(&self.forwards).drain() {
            if let Some(idle) = entry.idle {
                idle.abort();
            }
        }
    }

    /// `readDiff`.
    pub(crate) async fn read_diff(
        &self,
        machine: &str,
        repo_path: &str,
    ) -> Result<(String, bool), FleetError> {
        if !is_machine(machine) || !is_repo_path(repo_path) {
            return Err(FleetError::bad_input("invalid repository path"));
        }
        let home = self.wake(machine).await?;
        let script = [
            format!("cd '{repo_path}' || exit 3"),
            r####"echo "### git status"; git status --short --branch"####.to_owned(),
            r####"echo; echo "### Commit tren nhanh, chua co tren origin/main"; git log --oneline origin/main..HEAD | head -50"####.to_owned(),
            "git diff --stat origin/main...HEAD | tail -40".to_owned(),
            r####"echo; echo "### Thay doi chua commit"; git diff HEAD --stat; echo; git diff HEAD"####.to_owned(),
            r####"echo; echo "### File moi chua commit""####.to_owned(),
            format!(
                r####"git ls-files --others --exclude-standard | head -{DIFF_NEW_FILES} | while IFS= read -r f; do echo "### File mới: $f"; if grep -Iq . "$f" 2>/dev/null; then head -c {DIFF_NEW_FILE_BYTES} "$f" | sed 's/^/+/'; echo; else echo "(file nhi phan hoac rong)"; fi; done"####
            ),
        ]
        .join("; ");
        let line = format!("{{ {script}; }} 2>&1 | head -c {}", DIFF_MAX_BYTES + 1);
        let answer = self
            .run(
                &["exec", machine, "--timeout", "120", "--", &line],
                &home,
                None,
            )
            .await;
        if answer.code != 0 {
            return Err(FleetError::failed(last_line(&answer.stdout)));
        }
        let truncated = answer.stdout.len() > DIFF_MAX_BYTES;
        let text = if truncated {
            slice_utf16(&answer.stdout, DIFF_MAX_BYTES).to_owned()
        } else {
            answer.stdout
        };
        Ok((text, truncated))
    }

    /// `readHistory`: one session's scrollback, newest 1.5 MB on whole lines.
    pub(crate) async fn read_history(
        &self,
        machine: &str,
        session: &str,
    ) -> Result<(String, bool), FleetError> {
        if !is_machine(machine) || !is_session(session) {
            return Err(FleetError::bad_input("invalid session"));
        }
        let home = self.wake(machine).await?;
        let script = format!(
            r#"out=$(tmux capture-pane -p -e -J -S -{HISTORY_LINES} -t '{session}' 2>&1) || {{ echo "$out"; exit 1; }}; printf '%s\n' "$out" | tail -c {}"#,
            HISTORY_MAX_BYTES + 1
        );
        let answer = self
            .run(
                &["exec", machine, "--timeout", "60", "--", &script],
                &home,
                None,
            )
            .await;
        if answer.code != 0 {
            return Err(FleetError::failed(last_line(&answer.stdout)));
        }
        let bytes = answer.stdout.as_bytes();
        if bytes.len() <= HISTORY_MAX_BYTES {
            return Ok((answer.stdout, false));
        }
        let kept = String::from_utf8_lossy(&bytes[bytes.len() - HISTORY_MAX_BYTES..]).into_owned();
        let start = kept.find('\n').map_or(0, |at| at + 1);
        Ok((kept[start..].to_owned(), true))
    }

    /// `gitRunner`: a git runner pinned to the account owning `machine`.
    pub(crate) async fn git_runner(
        self: &Arc<Self>,
        machine: &str,
    ) -> Result<RemoteGit, FleetError> {
        if !is_machine(machine) {
            return Err(FleetError::bad_input("invalid machine"));
        }
        let home = self.wake(machine).await?;
        Ok(RemoteGit {
            cloud: Arc::clone(self),
            machine: machine.to_owned(),
            home,
        })
    }

    /// The runner of a machine `git_runner` already woke (the stub's `gitRunner` wakes once, as
    /// Node's does, and each of its runs comes here): the account is looked up, nothing is woken.
    pub(crate) async fn woken_git(
        self: &Arc<Self>,
        machine: &str,
    ) -> Result<RemoteGit, FleetError> {
        if !is_machine(machine) {
            return Err(FleetError::bad_input("invalid machine"));
        }
        let home = self.account_for(machine).await?;
        Ok(RemoteGit {
            cloud: Arc::clone(self),
            machine: machine.to_owned(),
            home,
        })
    }

    /// `sendDiffComment`: pasted through the reported tmux session; only the fixed tmux line runs.
    pub(crate) async fn send_diff_comment(
        &self,
        machine: &str,
        session: &str,
        file: &str,
        line: f64,
        snippet: &str,
        content: &str,
    ) -> Result<(), FleetError> {
        let content = trim_js(content);
        let safe_line = line.fract() == 0.0 && line.abs() <= 9_007_199_254_740_991.0;
        if !is_machine(machine)
            || !is_session(session)
            || trim_js(file).is_empty()
            || utf16_len(file) > 500
            || !safe_line
            || line < 1.0
            || utf16_len(snippet) > COMMENT_SNIPPET_MAX
            || content.is_empty()
            || utf16_len(content) > COMMENT_MAX
        {
            return Err(FleetError::bad_input("invalid diff comment"));
        }
        let text = format!("[Nhận xét trên diff] {file}:{line}\n{snippet}\nNhận xét: {content}");
        let home = self.wake(machine).await?;
        self.paste(machine, &home, session, "", &text).await
    }

    /// `typeTask`: hands a message to the session of a running task. Never wakes a machine.
    pub(crate) async fn type_task(
        &self,
        machine: &str,
        slug: &str,
        text: &str,
    ) -> Result<(), FleetError> {
        if !is_machine(machine) || !is_task_slug(slug) || utf16_len(text) > PROMPT_MAX {
            return Err(FleetError::bad_input("invalid message"));
        }
        let home = self.account_for(machine).await?;
        // Only into an agent that still runs: after it left, the pane is a shell.
        let guard = format!("test \"$(tmux show-options -qv -t '{slug}' @cloud_agent)\" = 1 && ");
        self.paste(machine, &home, slug, &guard, text).await
    }

    /// Types `text` into a tmux session and sends it.
    async fn paste(
        &self,
        machine: &str,
        home: &Path,
        session: &str,
        guard: &str,
        text: &str,
    ) -> Result<(), FleetError> {
        let buffer = format!("board-{}", random_uuid());
        let script = format!(
            r#"{guard}tmux load-buffer -b '{buffer}' - && {{ tmux paste-buffer -b '{buffer}' -p -t '{session}'; rc=$?; tmux delete-buffer -b '{buffer}'; test "$rc" -eq 0; }} && tmux send-keys -t '{session}' Enter"#
        );
        let answer = self
            .run(
                &["exec", machine, "--timeout", "30", "--stdin", "--", &script],
                home,
                Some(text),
            )
            .await;
        if answer.code != 0 {
            return Err(FleetError::failed(last_line(&answer.stdout)));
        }
        Ok(())
    }

    /// `peekAsking`: never wakes a machine; any failure reads as nobody asking.
    pub(crate) async fn peek_asking(
        &self,
        machine: &str,
        sessions: &[String],
    ) -> BTreeMap<String, String> {
        if !is_machine(machine) || !sessions.iter().all(|name| is_session(name)) {
            return BTreeMap::new();
        }
        let Ok(home) = self.account_for(machine).await else {
            return BTreeMap::new();
        };
        let timeout = ASK_PEEK_TIMEOUT_S.to_string();
        let answer = self
            .run(
                &[
                    "exec",
                    machine,
                    "--timeout",
                    &timeout,
                    "--",
                    PANE_PEEK_SCRIPT,
                ],
                &home,
                None,
            )
            .await;
        if answer.code != 0 {
            return BTreeMap::new();
        }
        parse_pane_peek(&answer.stdout)
            .into_iter()
            .filter(|(name, _)| sessions.contains(name))
            .collect()
    }

    /// `tailTask`: what the session of a task said since `offset`, as `cloud-giao --tail` gives it.
    /// Never wakes a machine.
    pub(crate) async fn tail_task(
        &self,
        machine: &str,
        slug: &str,
        offset: u64,
    ) -> Result<Tail, FleetError> {
        if !is_machine(machine) || !is_task_slug(slug) {
            return Err(FleetError::bad_input("invalid task"));
        }
        let home = self.account_for(machine).await?;
        let from = offset.to_string();
        let argv = [
            "exec",
            machine,
            "--timeout",
            "20",
            "--",
            "cloud-giao",
            "--tail",
            slug,
            &from,
        ];
        let answer = self.run(&argv, &home, None).await;
        let parsed = answer.stdout.split_once('\n').and_then(|(head, text)| {
            let (from, status) = head.strip_prefix("FROM ")?.split_once(' ')?;
            let (changes, text) = counted(text);
            Some(Tail {
                from: from.parse().ok()?,
                text: text.to_owned(),
                status: status.to_owned(),
                changes,
            })
        });
        parsed
            .filter(|_| answer.code == 0)
            .ok_or_else(|| FleetError::failed("no text from the machine"))
    }

    /// `stopTask`: closes the session of a task; its folder stays.
    pub(crate) async fn stop_task(&self, machine: &str, slug: &str) -> Result<(), FleetError> {
        if !is_machine(machine) || !is_task_slug(slug) {
            return Err(FleetError::bad_input("invalid task"));
        }
        let home = self.account_for(machine).await?;
        let script = stop_script(slug);
        let argv = ["exec", machine, "--timeout", "30", "--", &script];
        let answer = self.run(&argv, &home, None).await;
        if answer.code != 0 {
            return Err(FleetError::failed("could not stop the session"));
        }
        Ok(())
    }

    /// `peekPrompts`: a failure keeps the caller's previous answer.
    pub(crate) async fn peek_prompts(
        &self,
        machine: &str,
    ) -> Result<BTreeMap<String, Vec<String>>, FleetError> {
        if !is_machine(machine) {
            return Ok(BTreeMap::new());
        }
        let home = self.account_for(machine).await?;
        let timeout = PROMPT_PEEK_TIMEOUT_S.to_string();
        let answer = self
            .run(
                &[
                    "exec",
                    machine,
                    "--timeout",
                    &timeout,
                    "--stdin",
                    "--",
                    "bash",
                    "-s",
                ],
                &home,
                Some(PANE_PROMPTS_SCRIPT),
            )
            .await;
        if answer.code != 0 {
            return Err(FleetError::failed(format!(
                "prompt read exit {}",
                answer.code
            )));
        }
        Ok(parse_pane_prompts(&answer.stdout))
    }

    /// `readRunningTmux`: the tmux sessions of every running machine, for a hub that is down.
    pub(crate) async fn read_running_tmux(&self) -> Result<Arc<Value>, FleetError> {
        // A caller that comes while a read runs waits here, then finds its answer cached.
        let _turn = self.reading.lock().await;
        if let Some((at, response)) = lock(&self.fallback).as_ref()
            && at.elapsed() < ASK_CACHE
        {
            return Ok(Arc::clone(response));
        }
        let homes = config_homes(&self.home).await;
        let listings = futures_join(
            homes
                .iter()
                .map(|home| self.run(&["ls", "--json"], home, None)),
        )
        .await;
        let mut owner: Vec<(String, PathBuf)> = Vec::new();
        let mut asleep: Vec<String> = Vec::new();
        let mut twins: Vec<String> = Vec::new();
        for (home, listing) in homes.iter().zip(&listings) {
            for (name, running) in listed_machines(&listing.stdout) {
                if !is_machine(&name) {
                    continue;
                }
                if owner.iter().any(|(known, _)| *known == name) || asleep.contains(&name) {
                    twins.push(name);
                    continue;
                }
                if running {
                    owner.push((name, home.clone()));
                } else {
                    asleep.push(name);
                }
            }
        }
        let now = now_ms();
        let timeout = PROMPT_PEEK_TIMEOUT_S.to_string();
        let answers = futures_join(owner.iter().map(|(name, home)| {
            let timeout = &timeout;
            async move {
                let answer = self
                    .run(
                        &["exec", name, "--timeout", timeout, "--", TMUX_PANES_SCRIPT],
                        home,
                        None,
                    )
                    .await;
                // One that answers nothing is dozing off: still there, to be woken when needed.
                if answer.code != 0 {
                    return silent(name);
                }
                json!({ "agent_id": name, "received_at": js_num(now), "sessions": [], "repos": [],
                    "tmux": parse_tmux_panes(&answer.stdout, now / 1000.0) })
            }
        }))
        .await;
        let mut machines: Vec<Value> = answers;
        machines.extend(asleep.iter().map(|name| silent(name)));
        for machine in &mut machines {
            if twins
                .iter()
                .any(|twin| machine["agent_id"] == twin.as_str())
            {
                machine["twin"] = json!(true);
            }
        }
        let response = Arc::new(json!({ "now": js_num(now), "machines": machines }));
        *lock(&self.fallback) = Some((Instant::now(), Arc::clone(&response)));
        Ok(response)
    }
}

/// A machine that sleeps, or says nothing.
fn silent(name: &str) -> Value {
    json!({ "agent_id": name, "received_at": 0, "sessions": [], "repos": [], "tmux": [] })
}

/// `Promise.all` over futures of one type, in order.
pub(crate) async fn futures_join<F: std::future::Future>(
    futures: impl IntoIterator<Item = F>,
) -> Vec<F::Output> {
    let mut set = Vec::new();
    for future in futures {
        set.push(Box::pin(future));
    }
    let mut out = Vec::with_capacity(set.len());
    // Polled together: each `join` of the pinned futures runs them concurrently.
    let results = join_all(set).await;
    out.extend(results);
    out
}

async fn join_all<F: std::future::Future + Unpin>(mut futures: Vec<F>) -> Vec<F::Output> {
    let mut outputs: Vec<Option<F::Output>> = futures.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (future, output) in futures.iter_mut().zip(outputs.iter_mut()) {
            if output.is_some() {
                continue;
            }
            match std::pin::Pin::new(&mut *future).poll(cx) {
                std::task::Poll::Ready(value) => *output = Some(value),
                std::task::Poll::Pending => pending = true,
            }
        }
        if pending {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    outputs.into_iter().flatten().collect()
}

/// Closes a task's session. Its record says so first: the keeper reopens every task still marked
/// at work when the machine starts again.
fn stop_script(slug: &str) -> String {
    format!(
        "f=\"$HOME/.cloud-viec/{slug}.json\"; if [ -f \"$f\" ]; then \
         sed -i.bak 's/\"status\": \"dang-lam\"/\"status\": \"dung\"/' \"$f\" && rm -f \"$f.bak\" \
         || exit 1; fi; \
         tmux has-session -t '={slug}' 2>/dev/null || exit 0; tmux kill-session -t '={slug}'"
    )
}

#[cfg(test)]
#[path = "cloud_tests.rs"]
mod tests;

/// A session number as Claude Code writes it.
fn is_task_session(id: &str) -> bool {
    let groups: Vec<usize> = id.split('-').map(str::len).collect();
    groups == [8, 4, 4, 4, 12] && id.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
}

/// What `cloud-giao --tail` answered.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Tail {
    pub from: u64,
    pub text: String,
    pub status: String,
    /// Lines added, removed and files changed, from a machine new enough to count.
    pub changes: Option<[u32; 3]>,
}

/// Takes the line of counts off the front of the text, when there is one.
fn counted(text: &str) -> (Option<[u32; 3]>, &str) {
    let Some(rest) = text.strip_prefix("DEM ") else {
        return (None, text);
    };
    let (line, text) = rest.split_once('\n').unwrap_or((rest, ""));
    let numbers: Vec<u32> = line.split(' ').filter_map(|n| n.parse().ok()).collect();
    (numbers.try_into().ok(), text)
}
