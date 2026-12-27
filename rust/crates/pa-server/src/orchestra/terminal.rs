//! F5: terminals in the project's folder or where a job works, through the terminal service of the
//! Board. The user types there, so nothing asks. A shell stays while nobody looks; it ends when it is
//! closed, with its conductor or job and with the app.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_domain::company::native_launch::RunnerCommand;
use pa_orchestra::contract::terminal::{Input, List, Named, Push as Shown, Resize, Start};
use pa_orchestra::contract::terminal::{Terminal, Terminals as Listed};
use pa_orchestra::is_parents_variable;
use pa_orchestra::service::Service;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{OnceCell, oneshot};

use super::feature::{Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND, data};
use super::machines::cloud::{self, Fleet};
use crate::company::services::Services;
use crate::terminals::{Frame, Session, Spawn, Terminals};

pub(super) const SPEC: Spec = Spec {
    name: "terminal",
    build: Some(build),
};

/// What the terminal service keeps alive at once.
const MAX_OPEN: usize = 28;
/// Bytes of one push: written as JSON a control character takes six, and a message holds 256 KB.
const PIECE_BYTES: usize = 40_000;
/// How often a busy conductor is looked at, to see whether it was removed.
const LOOK_EVERY: Duration = Duration::from_secs(1);

const NO_CONDUCTOR: &str = "Không thấy nhạc trưởng này";
const NO_FOLDER: &str = "Không thấy thư mục dự án";
const NO_JOB: &str = "Không thấy việc này";
const NO_WORKTREE: &str = "Việc này không có worktree riêng";
const WORKTREE_GONE: &str = "Worktree của việc này không còn";
const NOT_THERE_YET: &str = "Việc này chưa chạy trên máy đó";
const GONE: &str = "Terminal này đã đóng";
const TOO_MANY: &str = "Đang mở quá nhiều terminal";
const UNAVAILABLE: &str = "Chưa mở được terminal";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Shells::new(context))
}

type OpenShells = Arc<Mutex<BTreeMap<String, Shell>>>;

struct Shells {
    context: Arc<Context>,
    fleet: Box<dyn Fleet>,
    terminals: OnceCell<Arc<Terminals>>,
    /// The shells that run, by `terminalId`.
    open: OpenShells,
    last: AtomicI64,
}

/// Where a shell opens.
#[derive(Debug, PartialEq)]
enum Place {
    /// In a folder of this computer.
    Here(String),
    /// In the worktree of a task on another machine.
    There { machine: String, slug: String },
}

/// What runs in a terminal.
#[derive(Deserialize)]
struct Program {
    file: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

struct Shell {
    conductor: String,
    job: Option<String>,
    title: String,
    session: Arc<Session>,
    /// Dropped with the shell, which ends the task that watches its conductor.
    _runs: oneshot::Sender<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a job works; its own worktree or its worker's folder on this computer.
fn place(service: &Service, id: &str, job: Option<&str>) -> Result<Place, String> {
    let orchestra = service.orchestra(id).ok_or(NO_CONDUCTOR)?;
    let Some(job) = job else {
        return Ok(Place::Here(orchestra.folder));
    };
    let job = orchestra.jobs.into_iter().find(|one| one.id == job);
    let job = job.ok_or(NO_JOB)?;
    if let Some(machine) = job.machine {
        // A task's branch there is named after the machine and the task.
        let task = job.branch.as_deref().unwrap_or_default();
        let task = task.strip_prefix(&format!("cloud/{machine}-"));
        let slug = task.ok_or(NOT_THERE_YET)?.to_owned();
        return Ok(Place::There { machine, slug });
    }
    let worker = job.to.and_then(|worker| service.orchestra(&worker));
    let folder = job.folder.or(worker.map(|worker| worker.folder));
    Ok(Place::Here(folder.ok_or(NO_WORKTREE)?))
}

impl Shells {
    fn new(context: &Arc<Context>) -> Self {
        Self {
            context: Arc::clone(context),
            fleet: Box::new(cloud::Service::default()),
            terminals: OnceCell::new(),
            open: Arc::default(),
            last: AtomicI64::new(0),
        }
    }

    async fn terminals(&self) -> Result<&Arc<Terminals>, String> {
        let start = || async {
            let settings = pa_services::Settings::default();
            let started = Services::start("terminal", &settings, pa_rpc::Registry::new()).await;
            let services = started.map_err(|_| UNAVAILABLE.to_owned())?;
            Ok(Terminals::new(Arc::new(services), true))
        };
        self.terminals.get_or_try_init(start).await
    }

    fn session(&self, terminal_id: &str) -> Result<Arc<Session>, String> {
        let open = lock(&self.open);
        let shell = open.get(terminal_id).ok_or(GONE)?;
        Ok(Arc::clone(&shell.session))
    }

    fn list(&self, wanted: &List) -> Listed {
        let open = lock(&self.open);
        let mine = open
            .iter()
            .filter(|(_, s)| s.conductor == wanted.id && s.job == wanted.job_id);
        let terminals = mine.map(|(id, shell)| Terminal {
            terminal_id: id.clone(),
            title: shell.title.clone(),
        });
        Listed {
            terminals: terminals.collect(),
        }
    }

    async fn start(&self, wanted: Start) -> Result<Terminal, String> {
        let place = place(&self.context.service, &wanted.id, wanted.job_id.as_deref())?;
        if lock(&self.open).len() >= MAX_OPEN {
            return Err(TOO_MANY.to_owned());
        }
        let missing = if wanted.job_id.is_some() {
            WORKTREE_GONE
        } else {
            NO_FOLDER
        };
        let (title, cwd, program) = self.program(place, missing).await?;
        let mut env = blanked(std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()));
        env.extend(program.env);
        let number = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        let session = self.terminals().await?.create(&Spawn {
            id: number,
            file: program.file,
            args: program.args,
            cwd,
            env,
        });
        let session = session.ok_or(UNAVAILABLE)?;
        session.resize(wanted.cols.into(), wanted.rows.into());
        let terminal = Terminal {
            terminal_id: format!("t{number}"),
            title,
        };
        self.keep(wanted.id, wanted.job_id, &terminal, session);
        Ok(terminal)
    }

    /// The title, the folder here and the program of a shell; `missing` when its folder is not there.
    async fn program(
        &self,
        place: Place,
        missing: &str,
    ) -> Result<(String, String, Program), String> {
        let folder = match place {
            Place::Here(folder) => folder,
            Place::There { machine, slug } => {
                let program = self.fleet.call("taskShell", json!([machine, slug])).await?;
                let program = Program::deserialize(program).map_err(|_| UNAVAILABLE)?;
                let home = self.context.config.home.to_string_lossy().into_owned();
                return Ok((machine, home, program));
            }
        };
        if !tokio::fs::metadata(&folder).await.is_ok_and(|m| m.is_dir()) {
            return Err(missing.to_owned());
        }
        let shell = self.context.config.shell.clone().unwrap_or_else(user_shell);
        let program = Program {
            file: shell.file,
            args: shell.args,
            env: BTreeMap::new(),
        };
        Ok((title(&program.file), folder, program))
    }

    /// Lists the shell until it exits, and ends it when its conductor or its job is removed.
    fn keep(
        &self,
        conductor: String,
        job: Option<String>,
        terminal: &Terminal,
        session: Arc<Session>,
    ) {
        let (runs, ended) = oneshot::channel();
        let shell = Shell {
            conductor: conductor.clone(),
            job: job.clone(),
            title: terminal.title.clone(),
            session: Arc::clone(&session),
            _runs: runs,
        };
        let id = terminal.terminal_id.clone();
        lock(&self.open).insert(id.clone(), shell);
        let open = Arc::clone(&self.open);
        session.on_exit(move |_| drop(lock(&open).remove(&id)));
        let service = Arc::clone(&self.context.service);
        tokio::spawn(async move {
            tokio::select! {
                () = removed(&service, &conductor, job.as_deref()) => session.dispose(),
                _ = ended => {}
            }
        });
    }
}

/// Resolves once the conductor, or its job, is gone.
async fn removed(service: &Service, conductor: &str, job: Option<&str>) {
    let mut changes = service.changes();
    let there = || {
        let orchestra = service.orchestra(conductor)?;
        job.is_none_or(|job| orchestra.jobs.iter().any(|one| one.id == job))
            .then_some(())
    };
    while there().is_some() {
        tokio::time::sleep(LOOK_EVERY).await;
        if changes.changed().await.is_err() {
            return;
        }
    }
}

impl Feature for Shells {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "terminal.list" => data(self.list(&request.params()?)),
                "terminal.start" => data(self.start(request.params()?).await?),
                "terminal.input" => {
                    let input: Input = request.params()?;
                    self.session(&input.terminal_id)?.write(&input.data);
                    Ok(Value::Null)
                }
                "terminal.resize" => {
                    let size: Resize = request.params()?;
                    let session = self.session(&size.terminal_id)?;
                    session.resize(size.cols.into(), size.rows.into());
                    Ok(Value::Null)
                }
                "terminal.end" => {
                    let named: Named = request.params()?;
                    self.session(&named.terminal_id)?.dispose();
                    Ok(Value::Null)
                }
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }

    fn open(self: Arc<Self>, request: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move {
            let named: Named = request.params()?;
            let session = self.session(&named.terminal_id)?;
            // The frames end without an exit when this client was too slow: it gets the screen anew.
            loop {
                // On its own: a tab left meanwhile ends this task, and an attach cut short would
                // hold all further output for nobody.
                let attaching = Arc::clone(&session);
                let attached = tokio::spawn(async move { attaching.attach().await }).await;
                let mut frames = attached.map_err(|error| error.to_string())?;
                while let Some(frame) = frames.recv().await {
                    let ended = matches!(frame, Frame::Exit(_));
                    show(&push, frame).await?;
                    if ended {
                        return Ok(());
                    }
                }
            }
        })
    }

    fn busy(&self) -> bool {
        !lock(&self.open).is_empty()
    }

    fn shutdown(self: Arc<Self>) -> Task<()> {
        Box::pin(async move {
            if let Some(terminals) = self.terminals.get() {
                terminals.dispose_all().await;
            }
            lock(&self.open).clear();
        })
    }
}

/// Sends a frame, a long one in pieces: a screen with its whole history can pass what a message
/// holds.
async fn show(push: &Push, frame: Frame) -> Result<(), String> {
    let (text, size) = match frame {
        Frame::Exit(code) => return push.send(Shown::Ended { code: Some(code) }).await,
        Frame::Replay { data, cols, rows } => (data, Some((cols, rows))),
        Frame::Output(data) => (data, None),
    };
    for (at, piece) in pieces(&text).into_iter().enumerate() {
        let data = piece.to_owned();
        let shown = match size {
            Some((cols, rows)) if at == 0 => Shown::Screen { data, cols, rows },
            _ => Shown::Output { data },
        };
        push.send(shown).await?;
    }
    Ok(())
}

/// The text cut between characters; one empty piece when it is empty.
fn pieces(mut text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    while text.len() > PIECE_BYTES {
        let (piece, rest) = text.split_at(text.floor_char_boundary(PIECE_BYTES));
        pieces.push(piece);
        text = rest;
    }
    pieces.push(text);
    pieces
}

/// The variables of a parent session and of the Board, emptied: a terminal takes the app's whole
/// environment and can only be given other values. Claude Code reads an empty one as not set.
fn blanked(names: impl Iterator<Item = String>) -> Vec<(String, String)> {
    names
        .filter(|name| is_parents_variable(name))
        .map(|name| (name, String::new()))
        .collect()
}

fn title(program: &str) -> String {
    let stem = Path::new(program).file_stem();
    let stem = stem.unwrap_or_default().to_string_lossy();
    match stem.as_ref() {
        "pwsh" | "powershell" => "PowerShell".to_owned(),
        other => other.to_owned(),
    }
}

/// PowerShell 7 when it is on PATH, else the one every Windows has.
#[cfg(windows)]
fn user_shell() -> RunnerCommand {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let newer = std::env::split_paths(&path)
        .map(|folder| folder.join("pwsh.exe"))
        .find(|program| program.is_file());
    let program = newer.unwrap_or_else(|| {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
    });
    RunnerCommand {
        file: program.to_string_lossy().into_owned(),
        args: vec!["-NoLogo".to_owned()],
    }
}

#[cfg(not(windows))]
fn user_shell() -> RunnerCommand {
    let shell = std::env::var_os("SHELL").map(PathBuf::from);
    let shell = shell.filter(|program| program.is_file());
    let shell = shell.unwrap_or_else(|| PathBuf::from("/bin/sh"));
    RunnerCommand {
        file: shell.to_string_lossy().into_owned(),
        args: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestra::feature;

    /// A fleet whose machine is this computer: its shell says who asked.
    struct Here;

    impl Fleet for Here {
        fn call(&self, method: &'static str, args: Value) -> Task<Result<Value, String>> {
            let said = format!("{method} {} {}", args[0], args[1]).replace('"', "");
            let (file, args) = if cfg!(windows) {
                (
                    "cmd.exe",
                    ["/D", "/K", &format!("echo {said}")].map(str::to_owned),
                )
            } else {
                (
                    "/bin/sh",
                    [
                        "-c".to_owned(),
                        format!("echo {said} $WHO; cat"),
                        String::new(),
                    ],
                )
            };
            let shell = json!({ "file": file, "args": args, "env": { "WHO": "me" } });
            Box::pin(async move { Ok(shell) })
        }
    }

    /// The conductor `o1` with a job on `danh3` that started, one that waits, and the worker `o2`
    /// that has a job of it.
    async fn conductors() -> (PathBuf, Arc<Service>, Shells) {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-server-terminal-{id}"));
        std::fs::create_dir_all(&root).unwrap();
        let job = |id: &str, more: Value| {
            let mut job = json!({ "id": id, "title": id, "after": [], "state": "run", "tail": [] });
            job.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            job
        };
        let jobs = [
            job(
                "j1",
                json!({ "machine": "danh3", "branch": "cloud/danh3-orch-o1-p1-0" }),
            ),
            job("j2", json!({ "machine": "danh3" })),
            job("j3", json!({ "to": "o2" })),
            job(
                "j4",
                json!({ "machine": "danh4", "branch": "cloud/danh3-orch-o1-p1-0" }),
            ),
        ];
        let one = |id: &str, folder: PathBuf, jobs: &[Value]| {
            json!({ "id": id, "name": id, "folder": folder, "look": 0, "session": null, "next": 9,
                "jobs": jobs, "chat": [] })
        };
        let saved = json!({ "next": 3, "orchestras":
            [one("o1", root.clone(), &jobs), one("o2", root.join("worker"), &[])] });
        let file = root.join("orchestra.json");
        std::fs::write(&file, saved.to_string()).unwrap();
        let service = Service::start(pa_orchestra::service::Config {
            file,
            claude: "no-such-program".into(),
            extra_args: Vec::new(),
            idle: Duration::from_mins(1),
            omp: None,
            sessions: None,
        });
        let service = service.await.unwrap();
        let context = Arc::new(Context {
            config: crate::orchestra::Config::new(root.clone(), root.clone()),
            service: Arc::clone(&service),
        });
        let shells = Shells {
            fleet: Box::new(Here),
            ..Shells::new(&context)
        };
        (root, service, shells)
    }

    fn start_of(job: &str) -> Start {
        let params = json!({ "id": "o1", "jobId": job, "cols": 80, "rows": 24 });
        serde_json::from_value(params).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_on_another_machine_gets_a_shell_there() {
        let (root, service, shells) = conductors().await;
        let terminal = shells.start(start_of("j1")).await.unwrap();
        assert_eq!(terminal.title, "danh3");
        let session = shells.session(&terminal.terminal_id).unwrap();
        let mut frames = session.attach().await;
        let mut text = String::new();
        while !text.contains("taskShell danh3 orch-o1-p1-0") {
            let frame = tokio::time::timeout(Duration::from_secs(15), frames.recv());
            match frame.await.unwrap().unwrap() {
                Frame::Replay { data, .. } | Frame::Output(data) => text += &data,
                Frame::Exit(code) => panic!("ended with {code}: {text}"),
            }
        }
        Arc::new(shells).shutdown().await;
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_job_not_started_on_its_machine_gets_no_shell() {
        let (root, service, shells) = conductors().await;
        for job in ["j2", "j4"] {
            let refused = shells.start(start_of(job)).await;
            assert_eq!(refused, Err("Việc này chưa chạy trên máy đó".to_owned()));
        }
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_job_of_a_worker_is_where_the_worker_works() {
        let (root, service, shells) = conductors().await;
        let place = super::place(&service, "o1", Some("j3")).unwrap();
        assert_eq!(
            place,
            Place::Here(root.join("worker").to_string_lossy().into_owned())
        );
        let refused = shells.start(start_of("j3")).await;
        assert_eq!(refused, Err("Worktree của việc này không còn".to_owned()));
        service.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_long_screen_is_cut_into_pieces_a_message_holds() {
        // The worst text there is, with a character of two bytes across every cut.
        let text = format!("x{}", "\u{1b}é".repeat(60_000));
        let pieces = pieces(&text);
        assert_eq!(pieces.concat(), text);
        assert!(pieces.iter().all(|piece| feature::data(piece).is_ok()));
    }

    #[test]
    fn an_empty_screen_is_still_one_push() {
        assert_eq!(pieces(""), [""]);
    }

    #[test]
    fn only_the_variables_of_a_parent_session_and_of_the_board_are_emptied() {
        let names = [
            "CLAUDECODE",
            "CLAUDE_CODE_SESSION_ID",
            "HERDR_PANE_ID",
            "PIXEL_AGENTS_RPC",
            "PIXEL_AGENTS_RPC_TOKEN",
            "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_GIT_BASH_PATH",
            "PIXEL_AGENTS_INSTABOX",
            "PATH",
        ];
        let emptied = blanked(names.into_iter().map(str::to_owned));
        let names: Vec<&str> = emptied.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "CLAUDECODE",
                "CLAUDE_CODE_SESSION_ID",
                "HERDR_PANE_ID",
                "PIXEL_AGENTS_RPC",
                "PIXEL_AGENTS_RPC_TOKEN",
            ]
        );
        assert!(emptied.iter().all(|(_, value)| value.is_empty()));
    }

    #[test]
    fn the_users_shell_exists_and_has_a_name() {
        let shell = user_shell();
        assert!(Path::new(&shell.file).is_file(), "{}", shell.file);
        assert_ne!(title(&shell.file), "");
    }
}
