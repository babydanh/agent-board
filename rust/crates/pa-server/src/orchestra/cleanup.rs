//! Clean-up: the worktrees sessions left behind, and the removal of those that may go.

mod crew;
pub(super) mod quiet;
mod tidy_git;

pub(super) use crew::keep_tidy;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pa_orchestra::contract::tidy::{
    Crew, KeptPath, Leftover, LeftoverState, List, Remove, Removed, Sleep,
};
use pa_orchestra::wire::JobState;
use pa_orchestra::{Made, repository};
use tokio::sync::Mutex;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "tidy",
    build: Some(build),
};

pub(super) fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.unwrap_or_default().as_millis()).unwrap_or(i64::MAX)
}

const NOT_OURS: &str = "Không phải do app tạo";
const LOCKED: &str = "Đang bị khoá";
const IN_USE: &str = "Đang có con làm ở đây";
const DIRTY: &str = "Còn tệp chưa commit";
const PRIVATE: &str = "Có tệp riêng git bỏ qua: ";
const UNMERGED: &str = "Còn commit chưa gộp";
const FINE: &str = "Đã gộp, sạch";
const UNREADABLE: &str = "Không đọc được bằng git";
const GONE: &str = "Không còn trong danh sách";
const REFUSED: &str = "git không cho xoá";
/// Ignored folders any build makes again. Every other ignored file may be the only copy.
const REBUILT: [&str; 7] = [
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    "__pycache__",
    ".turbo",
];
/// Enough for any real worktree; a size past it is shown as far as it was counted.
const MAX_ENTRIES: usize = 200_000;

/// What the app knows: what it had made, where a child works now, and the projects to look at.
#[derive(Default)]
struct Records {
    made: Vec<Made>,
    busy: Vec<String>,
    folders: Vec<String>,
}

/// One entry of `git worktree list`.
struct Tree {
    path: String,
    branch: Option<String>,
    locked: bool,
}

/// The same folder however it was written.
fn same(path: &str) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path))
}

/// The worktrees of the usual place; the main one and the user's own elsewhere are not listed.
fn trees(listing: &str) -> Vec<Tree> {
    let one = |block: &str| {
        let value = |key: &str| block.lines().find_map(|line| line.strip_prefix(key));
        let path = value("worktree ")?.replace('\\', "/");
        path.contains("/.claude/worktrees/").then(|| Tree {
            path,
            branch: value("branch refs/heads/").map(str::to_owned),
            locked: block
                .lines()
                .any(|l| l == "locked" || l.starts_with("locked ")),
        })
    };
    listing.split("\n\n").filter_map(one).collect()
}

fn record<'a>(records: &'a Records, tree: &Tree) -> Option<&'a Made> {
    let here = same(&tree.path);
    // The newest record of that folder.
    records.made.iter().rev().find(|made| {
        made.child.branch == tree.branch
            && made
                .child
                .folder
                .as_deref()
                .is_some_and(|f| same(f) == here)
    })
}

/// Why the tree stays, or `None` when it may go.
async fn keeps(root: &Path, records: &Records, tree: &Tree) -> Result<Option<String>, String> {
    if tree.locked {
        return Ok(Some(LOCKED.to_owned()));
    }
    let here = same(&tree.path);
    if records
        .busy
        .iter()
        .any(|folder| same(folder).starts_with(&here))
    {
        return Ok(Some(IN_USE.to_owned()));
    }
    if here.exists()
        && let Some(why) = tidy_git::unsaved(&here).await?
    {
        return Ok(Some(why));
    }
    let Some(branch) = &tree.branch else {
        return Ok(Some(UNMERGED.to_owned()));
    };
    let merged = tidy_git::merged(root, branch).await?;
    Ok((!merged).then(|| UNMERGED.to_owned()))
}

async fn judge(root: &Path, records: &Records, tree: Tree) -> Leftover {
    let made = record(records, &tree);
    let (state, reason) = match made {
        None => (LeftoverState::NotOurs, NOT_OURS.to_owned()),
        Some(_) => match keeps(root, records, &tree).await {
            Ok(None) => (LeftoverState::Removable, FINE.to_owned()),
            Ok(Some(why)) => (LeftoverState::Kept, why),
            Err(_) => (LeftoverState::Kept, UNREADABLE.to_owned()),
        },
    };
    let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned());
    let folder = name(Path::new(&tree.path)).unwrap_or_default();
    let title = made.map_or(folder, |made| made.child.title.clone());
    let bytes = match state {
        LeftoverState::Removable => tidy_git::size(tree.path.clone()).await,
        _ => None,
    };
    Leftover {
        path: tree.path,
        branch: tree.branch,
        title,
        project: name(root).unwrap_or_default(),
        state,
        reason,
        bytes,
    }
}

/// The repositories of every folder the app knows, each once.
fn repositories(records: &Records) -> Vec<PathBuf> {
    let folders = records.made.iter().map(|made| &made.root);
    let mut roots: Vec<PathBuf> = folders
        .chain(&records.folders)
        .filter_map(|folder| repository(Path::new(folder)))
        .map(|(root, _)| same(&root))
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

async fn survey(records: &Records) -> List {
    let mut list = List {
        items: Vec::new(),
        trouble: None,
    };
    for root in repositories(records) {
        let Ok(listing) = tidy_git::worktrees(&root).await else {
            list.trouble = Some(UNREADABLE.to_owned());
            continue;
        };
        for tree in trees(&listing) {
            list.items.push(judge(&root, records, tree).await);
        }
    }
    list
}

/// Removes what may go among `paths`, judged anew: the list the user saw may be old.
async fn remove(records: &Records, paths: &[String]) -> Removed {
    let mut done = Removed {
        removed: Vec::new(),
        kept: Vec::new(),
    };
    let items = survey(records).await.items;
    for path in paths {
        let why = match items.iter().find(|item| &item.path == path) {
            None => Some(GONE.to_owned()),
            Some(item) if item.state != LeftoverState::Removable => Some(item.reason.clone()),
            Some(item) => tidy_git::discard(item)
                .await
                .err()
                .map(|()| REFUSED.to_owned()),
        };
        match why {
            None => done.removed.push(path.clone()),
            Some(reason) => done.kept.push(KeptPath {
                path: path.clone(),
                reason,
            }),
        }
    }
    done
}

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Cleanup {
        context: Arc::clone(context),
        removing: Mutex::new(()),
    })
}

struct Cleanup {
    context: Arc<Context>,
    /// One removal at a time, so a second press sees what the first did.
    removing: Mutex<()>,
}

impl Cleanup {
    fn records(&self) -> Records {
        let orchestras = self.context.service.orchestras();
        let jobs = orchestras.iter().flat_map(|one| &one.jobs);
        let at_work = |state: JobState| {
            !matches!(state, JobState::Done | JobState::Failed | JobState::Stopped)
        };
        Records {
            made: self.context.service.made(),
            busy: jobs
                .filter(|job| at_work(job.state))
                .filter_map(|job| job.folder.clone())
                .chain(orchestras.iter().map(|one| one.folder.clone()))
                .collect(),
            folders: orchestras.iter().map(|one| one.folder.clone()).collect(),
        }
    }

    async fn answer(&self, request: Request) -> Answer {
        match request.name.as_str() {
            "tidy.list" => data(survey(&self.records()).await),
            "tidy.sessions" => data(quiet::list(&self.context, now_ms()).await?),
            "tidy.sleep" => {
                let Sleep { session_ids } = request.params()?;
                data(quiet::sleep(&self.context, &session_ids, now_ms()).await?)
            }
            "tidy.remove" => {
                let Remove { paths } = request.params()?;
                let _one = self.removing.lock().await;
                data(remove(&self.records(), &paths).await)
            }
            "tidy.crew" => {
                let Crew { id, go } = request.params()?;
                let _one = self.removing.lock().await;
                data(crew::tidy(&self.context.service, id.as_deref(), go).await)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        }
    }
}

impl Feature for Cleanup {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(request).await })
    }
}

#[cfg(test)]
mod tests;
