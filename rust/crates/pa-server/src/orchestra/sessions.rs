//! F6: sessions started outside the app: in a terminal or in herdr. Listed, read, and taken over
//! by a new conductor. One that still runs is never taken over: two programs writing one session
//! file damage it.

pub(in crate::orchestra) mod claude;
mod files;
mod herdr;
mod moving;
mod omp;
mod process;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pa_orchestra::conductor::Chosen;
use pa_orchestra::contract::PastLine;
use pa_orchestra::contract::sessions::{List, Read, Session, Source, Take, Taken};
use pa_orchestra::service::SessionCheck;
use pa_orchestra::wire::Engine;
use serde_json::Value;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};
use super::shared::paging::{page, page_back};
use super::shared::redact::redact;
use super::{FILE_NAME, SERVER_JSON_DIR};

pub(super) const SPEC: Spec = Spec {
    name: "sessions",
    build: Some(build),
};

const PER_PAGE: usize = 30;
/// A file written this lately may belong to a program that keeps no record of its process.
const LIVE_AGE: Duration = Duration::from_mins(2);

const GONE: &str = "Không còn phiên này";
const RUNNING: &str = "Phiên này đang chạy ở nơi khác, đóng nó trước";
const DOUBT: &str = "Chưa rõ phiên này có đang chạy không, thử lại sau";
const ONLY_CLAUDE: &str = "Chưa tiếp tục được phiên omp, chỉ xem";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Sessions {
        context: Arc::clone(context),
        herdr: herdr::Herdr::default(),
    })
}

struct Sessions {
    context: Arc<Context>,
    herdr: herdr::Herdr,
}

/// Whether another program runs a session, by what Claude Code leaves on disk.
#[derive(Debug)]
pub(super) struct OnDisk {
    pub(super) claude_home: PathBuf,
}

impl SessionCheck for OnDisk {
    fn is_free(&self, session: &str, account: Option<&Path>) -> Result<(), String> {
        let home = account.unwrap_or(&self.claude_home);
        let running = claude::running(home, process::alive());
        let written = claude::written(home, session);
        if running.ids.contains(session) || written.is_some_and(is_fresh) {
            return Err(RUNNING.to_owned());
        }
        if running.doubt {
            return Err(DOUBT.to_owned());
        }
        Ok(())
    }
}

fn is_fresh(written: SystemTime) -> bool {
    written.elapsed().is_ok_and(|age| age < LIVE_AGE)
}

/// A listed session and where its conversation is.
struct Listed {
    session: Session,
    at: Place,
    /// The account whose folder it is in; `None` is the standard one.
    account: Option<Chosen>,
    /// It may run although nothing says so.
    doubt: bool,
}

enum Place {
    Claude(PathBuf),
    Omp(PathBuf),
    Pane(String),
}

/// The session ids of the app's own conductors, from its saved file.
pub(in crate::orchestra) fn own(home: &Path) -> HashSet<String> {
    let file = home.join(SERVER_JSON_DIR).join(FILE_NAME);
    let saved = fs::read(file).ok();
    let saved: Option<Value> = saved.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let conductors = saved.and_then(|saved| saved["orchestras"].as_array().cloned());
    let conductors = conductors.unwrap_or_default();
    let sessions = conductors.iter().filter_map(|c| c["session"].as_str());
    sessions.map(str::to_owned).collect()
}

fn millis(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// Where Claude Code keeps its sessions: its standard folder and those of the listed accounts, each
/// once. Reads the disk.
pub(in crate::orchestra) fn homes(context: &Context) -> Vec<claude::Home> {
    let standard = claude::Home {
        dir: context.config.claude_home.clone(),
        account: None,
    };
    let listed = context.service.claude_accounts().into_iter();
    let listed = listed.map(|account| claude::Home {
        dir: PathBuf::from(&account.dir),
        account: Some(account),
    });
    let mut seen = HashSet::new();
    std::iter::once(standard)
        .chain(listed)
        .filter(|home| seen.insert(home.dir.canonicalize().unwrap_or(home.dir.clone())))
        .collect()
}

/// The sessions on disk, without the app's own.
fn on_disk(home: &Path, homes: &[claude::Home]) -> Vec<Listed> {
    let alive = process::alive();
    let running = homes.iter().map(|home| claude::running(&home.dir, &alive));
    let running: Vec<claude::Running> = running.collect();
    let runs = |id: &str| running.iter().any(|r| r.ids.contains(id));
    let doubt = running.iter().any(|r| r.doubt);
    let own = own(home);
    let listed = |found: claude::Session, engine, at: fn(PathBuf) -> Place| Listed {
        session: Session {
            live: runs(&found.id) || is_fresh(found.file.modified),
            updated_at: millis(found.file.modified),
            engine,
            title: found.title,
            folder: found.folder,
            source: Source::Terminal,
            session_id: found.id,
        },
        at: at(found.file.path),
        account: found.account,
        doubt: engine == Engine::Claude && doubt,
    };
    let claude = claude::sessions(homes)
        .into_iter()
        .filter(|found| !own.contains(&found.id))
        .map(|found| listed(found, Engine::Claude, Place::Claude));
    // omp's files are named `<time>_<id>`.
    let id = |name: &str| Some(name.split_once('_')?.1.to_owned());
    let omp = omp::sessions(home)
        .into_iter()
        .filter(|found| !id(&found.id).is_some_and(|id| own.contains(&id)))
        .map(|found| listed(found, Engine::Omp, Place::Omp));
    claude.chain(omp).collect()
}

/// Marks the sessions herdr runs, and adds its agents that have no session file here.
fn join(mut listed: Vec<Listed>, agents: Vec<herdr::Agent>) -> Vec<Listed> {
    for agent in agents {
        let same = |l: &&mut Listed| agent.session.as_deref() == Some(&l.session.session_id);
        if let Some(found) = listed.iter_mut().find(same) {
            found.session.source = Source::Herdr;
            found.session.live = true;
            continue;
        }
        listed.push(Listed {
            session: Session {
                session_id: format!("{}{}", herdr::PREFIX, agent.pane),
                engine: agent.engine,
                title: redact(&agent.title),
                folder: agent.folder,
                updated_at: millis(SystemTime::now()),
                source: Source::Herdr,
                live: true,
            },
            at: Place::Pane(agent.pane),
            account: None,
            doubt: false,
        });
    }
    listed.sort_by_key(|l| std::cmp::Reverse(l.session.updated_at));
    listed
}

impl Sessions {
    async fn all(&self) -> Result<Vec<Listed>, String> {
        let config = &self.context.config;
        let context = Arc::clone(&self.context);
        let disk = move || on_disk(&context.config.home, &homes(&context));
        let disk = tokio::task::spawn_blocking(disk);
        let agents = self.herdr.agents(config.herdr.as_ref());
        let (disk, agents) = tokio::join!(disk, agents);
        Ok(join(disk.map_err(|error| error.to_string())?, agents))
    }

    /// By its id among what is listed: the page never names a path.
    async fn find(&self, id: &str) -> Result<Listed, String> {
        let all = self.all().await?;
        let found = all.into_iter().find(|l| l.session.session_id == id);
        found.ok_or_else(|| GONE.to_owned())
    }

    async fn list(&self, wanted: List) -> Answer {
        let query = wanted.query.unwrap_or_default().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&query);
        let sessions: Vec<Session> = self
            .all()
            .await?
            .into_iter()
            .map(|l| l.session)
            .filter(|s| has(&s.title) || has(&s.folder))
            .collect();
        data(page(sessions, wanted.after.as_deref(), PER_PAGE))
    }

    async fn read(&self, wanted: Read) -> Answer {
        let found = self.find(&wanted.session_id).await?;
        let lines: Vec<PastLine> = match found.at {
            Place::Pane(pane) => {
                let settings = self.context.config.herdr.as_ref();
                self.herdr.screen(settings, &pane).await.ok_or(GONE)?
            }
            Place::Claude(path) => blocking(move || claude::conversation(&path)).await?,
            Place::Omp(path) => blocking(move || omp::conversation(&path)).await?,
        };
        data(page_back(lines, wanted.after.as_deref()))
    }

    async fn take(&self, wanted: Take) -> Answer {
        let listed = self.find(&wanted.session_id).await?;
        if listed.doubt {
            return Err(DOUBT.to_owned());
        }
        let found = listed.session;
        if found.live {
            return Err(RUNNING.to_owned());
        }
        if found.engine != Engine::Claude {
            return Err(ONLY_CLAUDE.to_owned());
        }
        let service = &self.context.service;
        let (name, folder, session) = (&wanted.name, found.folder, &found.session_id);
        let id = match listed.account {
            Some(account) => service.adopt_with(account, name, folder, session).await?,
            None => service.adopt(name, folder, session).await?,
        };
        data(Taken { id })
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|error| error.to_string())
}

impl Feature for Sessions {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "sessions.list" => self.list(request.params()?).await,
                "sessions.read" => self.read(request.params()?).await,
                "sessions.open" => self.list_open().await,
                "sessions.move" => self.move_in(request.params()?).await,
                "sessions.take" => self.take(request.params()?).await,
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }

    fn shutdown(self: Arc<Self>) -> Task<()> {
        Box::pin(async move { self.herdr.stop().await })
    }
}
