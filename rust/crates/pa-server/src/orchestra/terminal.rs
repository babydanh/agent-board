//! F5: terminals in the project's folder, through the terminal service of the Board. The user types
//! there, so nothing asks. A shell stays while nobody looks; it ends when it is closed, with its
//! conductor and with the app.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_domain::company::native_launch::RunnerCommand;
use pa_orchestra::contract::terminal::{Input, List, Named, Push as Shown, Resize, Start};
use pa_orchestra::contract::terminal::{Terminal, Terminals as Listed};
use pa_orchestra::service::Service;
use serde_json::Value;
use tokio::sync::{OnceCell, oneshot};

use super::feature::{Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND, data};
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
const GONE: &str = "Terminal này đã đóng";
const TOO_MANY: &str = "Đang mở quá nhiều terminal";
const UNAVAILABLE: &str = "Chưa mở được terminal";

/// What a Claude Code session sets for its children: `claude` typed here must not think it belongs
/// to the session this app may have been started from. The list of `pa_orchestra::process`.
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

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Shells {
        context: Arc::clone(context),
        terminals: OnceCell::new(),
        open: Arc::default(),
        last: AtomicI64::new(0),
    })
}

type OpenShells = Arc<Mutex<BTreeMap<String, Shell>>>;

struct Shells {
    context: Arc<Context>,
    terminals: OnceCell<Arc<Terminals>>,
    /// The shells that run, by `terminalId`.
    open: OpenShells,
    last: AtomicI64,
}

struct Shell {
    conductor: String,
    title: String,
    session: Arc<Session>,
    /// Dropped with the shell, which ends the task that watches its conductor.
    _runs: oneshot::Sender<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shells {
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
        let mine = open.iter().filter(|(_, s)| s.conductor == wanted.id);
        let terminals = mine.map(|(id, shell)| Terminal {
            terminal_id: id.clone(),
            title: shell.title.clone(),
        });
        Listed {
            terminals: terminals.collect(),
        }
    }

    async fn start(&self, wanted: Start) -> Result<Terminal, String> {
        let service = &self.context.service;
        let folder = service.orchestra(&wanted.id).ok_or(NO_CONDUCTOR)?.folder;
        if !tokio::fs::metadata(&folder).await.is_ok_and(|m| m.is_dir()) {
            return Err(NO_FOLDER.to_owned());
        }
        if lock(&self.open).len() >= MAX_OPEN {
            return Err(TOO_MANY.to_owned());
        }
        let shell = self.context.config.shell.clone().unwrap_or_else(user_shell);
        let title = title(&shell.file);
        let number = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        let session = self.terminals().await?.create(&Spawn {
            id: number,
            file: shell.file,
            args: shell.args,
            cwd: folder,
            env: blanked(std::env::vars_os().filter_map(|(name, _)| name.into_string().ok())),
        });
        let session = session.ok_or(UNAVAILABLE)?;
        session.resize(wanted.cols.into(), wanted.rows.into());
        let terminal = Terminal {
            terminal_id: format!("t{number}"),
            title,
        };
        self.keep(wanted.id, &terminal, session);
        Ok(terminal)
    }

    /// Lists the shell until it exits, and ends it when its conductor is removed.
    fn keep(&self, conductor: String, terminal: &Terminal, session: Arc<Session>) {
        let (runs, ended) = oneshot::channel();
        let shell = Shell {
            conductor: conductor.clone(),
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
                () = removed(&service, &conductor) => session.dispose(),
                _ = ended => {}
            }
        });
    }
}

/// Resolves once the conductor is gone.
async fn removed(service: &Service, conductor: &str) {
    let mut changes = service.changes();
    while service.orchestra(conductor).is_some() {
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

/// The variables of a parent session, emptied: a terminal takes the app's whole environment and can
/// only be given other values. Claude Code reads an empty one as not set.
fn blanked(names: impl Iterator<Item = String>) -> Vec<(String, String)> {
    let matches = |name: &str, known: &str| {
        name == known || (known.ends_with('_') && name.starts_with(known))
    };
    names
        .filter(|name| SESSION_VARIABLES.iter().any(|known| matches(name, known)))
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
    fn only_the_variables_of_a_parent_session_are_emptied() {
        let names = [
            "CLAUDECODE",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_GIT_BASH_PATH",
            "PATH",
        ];
        let emptied = blanked(names.into_iter().map(str::to_owned));
        let names: Vec<&str> = emptied.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID"]);
        assert!(emptied.iter().all(|(_, value)| value.is_empty()));
    }

    #[test]
    fn the_users_shell_exists_and_has_a_name() {
        let shell = user_shell();
        assert!(Path::new(&shell.file).is_file(), "{}", shell.file);
        assert_ne!(title(&shell.file), "");
    }
}
