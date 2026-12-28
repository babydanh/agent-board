//! F1: what a job changed in its own worktree, read with git while somebody looks.

pub(super) mod git;
mod parse;
mod totals;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pa_orchestra::contract::changes::{
    ChangedFile, Changes, Diff, FileState, JobTotal, Open, Totals,
};
use pa_orchestra::permission::names_secret;
use pa_orchestra::wire::{Job, JobState, Orchestra};

use self::git::run;
use super::feature::{Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "changes",
    build: Some(build),
};

/// How often an open tab looks whether there is something new.
const EVERY: Duration = Duration::from_secs(3);
/// Running work that says nothing new is still read this often: a command writes files silently.
const AT_LATEST: Duration = Duration::from_secs(10);
const MAX_FILES: usize = 300;
const MAX_UNTRACKED: usize = 100;
/// The commit a branch starts from is shown with this many letters.
const SHORT: usize = 8;

const NO_CONDUCTOR: &str = "Không thấy nhạc trưởng này";
const NO_JOB: &str = "Không thấy việc này";
const NO_FILE: &str = "Không thấy tệp này trong phần đã đổi";
const SECRET: &str = "Tệp bí mật, không hiển thị";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Reader {
        context: Arc::clone(context),
        tally: totals::Tally::default(),
    })
}

struct Reader {
    context: Arc<Context>,
    tally: totals::Tally,
}

/// Where one job's changes are.
struct Place {
    branch: String,
    /// The commit the branch started from; `None` when the branch is gone.
    base: Option<String>,
    /// The job's worktree while it is there, else the project.
    dir: PathBuf,
    /// What is checked out there is compared, and what is not committed counts too.
    worktree: bool,
    /// The last commit, when what is checked out is not compared.
    tip: String,
    /// The folder is a worktree, which the card names.
    named: bool,
}

/// What shows that a job did something since it was read, and whether it still runs.
fn sign(orchestras: &[Orchestra], id: &str, job: &str) -> (String, bool) {
    let own = orchestras.iter().find(|one| one.id == id);
    let Some(job) = own.and_then(|one| one.jobs.iter().find(|j| j.id == job)) else {
        return (String::new(), false);
    };
    let worker = orchestras
        .iter()
        .find(|one| Some(&one.id) == job.to.as_ref());
    let said = worker.and_then(|one| one.chat.last());
    let mark = format!(
        "{:?}|{}|{}",
        job.state,
        job.tail.last().map_or("", String::as_str),
        said.map_or("", |item| item.id.as_str())
    );
    (mark, matches!(job.state, JobState::Run | JobState::Ask))
}

/// Finished work is read once; after that only what moved, or runs and was not read for long.
fn due(read: Option<(&str, Instant)>, running: bool, mark: &str, now: Instant) -> bool {
    read.is_none_or(|(last, at)| last != mark || (running && now.duration_since(at) >= AT_LATEST))
}

impl Reader {
    /// `None` for a job without a worktree of its own.
    async fn place(&self, id: &str, job: &str) -> Result<Option<Place>, String> {
        let orchestra = self.context.service.orchestra(id).ok_or(NO_CONDUCTOR)?;
        let job = orchestra.jobs.iter().find(|j| j.id == job).ok_or(NO_JOB)?;
        let Job {
            branch: Some(branch),
            ..
        } = job
        else {
            return Ok(self.below(id, &job.id));
        };
        let project = Path::new(&orchestra.folder);
        let trees = run(project, &["worktree", "list", "--porcelain"]).await?;
        let tree = parse::worktree_of(&trees.text, branch).filter(|dir| dir.is_dir());
        // The oldest entry of its reflog: where the branch was made.
        let log = run(project, &["log", "-g", "--format=%H", branch, "--"]).await;
        let base = log.ok().and_then(|log| {
            let oldest = log.text.lines().last();
            oldest.map(str::to_owned)
        });
        Ok(Some(Place {
            branch: branch.clone(),
            tip: branch.clone(),
            base,
            worktree: tree.is_some(),
            named: tree.is_some(),
            dir: tree.unwrap_or_else(|| project.to_path_buf()),
        }))
    }

    /// A job a worker did: from the commit it started on.
    fn below(&self, id: &str, job: &str) -> Option<Place> {
        let work = self.context.service.work_below(id, job)?;
        Some(Place {
            branch: String::new(),
            base: Some(work.from),
            dir: PathBuf::from(work.folder),
            worktree: work.until.is_none(),
            tip: work.until.unwrap_or_default(),
            named: work.own,
        })
    }

    async fn changes(&self, id: &str, job: &str) -> Result<Changes, String> {
        let Some(place) = self.place(id, job).await? else {
            return Ok(Changes {
                branch: None,
                base: None,
                files: Vec::new(),
                truncated: false,
            });
        };
        let (mut files, cut) = match &place.base {
            Some(base) => place.files(base).await?,
            None => (Vec::new(), false),
        };
        let truncated = cut || files.len() > MAX_FILES;
        files.truncate(MAX_FILES);
        Ok(Changes {
            base: place.base.map(|base| base.chars().take(SHORT).collect()),
            branch: Some(place.branch).filter(|branch| !branch.is_empty()),
            files,
            truncated,
        })
    }

    /// One git command after the other, for what the cards show.
    async fn totals(&self) -> Totals {
        let orchestras = self.context.service.orchestras();
        for (id, job, mark) in self.tally.due(&orchestras, Instant::now()) {
            let total = self.total(&id, &job).await;
            // On the job itself, so the numbers are there after a restart.
            if let Some(total) = &total {
                let counted = (total.added, total.removed, total.files);
                self.context.service.keep_changes(&id, &job, counted);
            }
            self.tally.keep(id, job, mark, total);
        }
        let jobs = totals::with_kept(self.tally.totals(), &self.context.service.orchestras());
        Totals { jobs }
    }

    async fn total(&self, id: &str, job: &str) -> Option<JobTotal> {
        let place = self.place(id, job).await.ok().flatten()?;
        let (files, _) = place.files(place.base.as_deref()?).await.ok()?;
        let sum = |count: fn(&ChangedFile) -> Option<u32>| files.iter().filter_map(count).sum();
        let folder = place.named.then(|| place.dir.file_name()).flatten();
        Some(JobTotal {
            id: id.to_owned(),
            job_id: job.to_owned(),
            added: sum(|f| f.added),
            removed: sum(|f| f.removed),
            files: u32::try_from(files.len()).unwrap_or(u32::MAX),
            worktree: folder.map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            branch: place.branch,
            at: None,
        })
    }

    /// Follows the counts while a page is in sight.
    async fn watch_totals(&self, push: Push) -> Result<(), String> {
        let mut shown = None;
        loop {
            let totals = self.totals().await;
            if shown.as_ref() != Some(&totals) {
                push.send(&totals).await?;
                shown = Some(totals);
            }
            tokio::time::sleep(EVERY).await;
        }
    }

    /// Follows one job's files while its tab is open.
    async fn watch_changes(&self, id: &str, job: &str, push: Push) -> Result<(), String> {
        let mut shown = None;
        let mut read: Option<(String, Instant)> = None;
        loop {
            let (mark, running) = sign(&self.context.service.orchestras(), id, job);
            let last = read.as_ref().map(|(mark, at)| (mark.as_str(), *at));
            if due(last, running, &mark, Instant::now()) {
                let changes = self.changes(id, job).await?;
                read = Some((mark, Instant::now()));
                if shown.as_ref() != Some(&changes) {
                    push.send(&changes).await?;
                    shown = Some(changes);
                }
            }
            tokio::time::sleep(EVERY).await;
        }
    }

    async fn diff(&self, wanted: Diff) -> Answer {
        let place = self.place(&wanted.id, &wanted.job_id).await?;
        let place = place.ok_or(NO_FILE)?;
        let base = place.base.clone().ok_or(NO_FILE)?;
        // Only a file of the list is read, so no path leads anywhere else.
        let (files, _) = place.files(&base).await?;
        let file = files
            .iter()
            .find(|f| f.path == wanted.path)
            .ok_or(NO_FILE)?;
        let from = file.from.as_deref();
        if names_secret(&file.path) || from.is_some_and(names_secret) {
            return Err(SECRET.to_owned());
        }
        let out = place.diff(&base, file).await?;
        data(parse::page(&out, wanted.after.as_deref()))
    }
}

impl Place {
    /// `diff` against the base; without a worktree, of the branch.
    async fn compare(
        &self,
        base: &str,
        options: &[&str],
        paths: &[&str],
    ) -> Result<git::Output, String> {
        let mut args = vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
        ];
        args.extend(options);
        args.push(base);
        if !self.worktree {
            args.push(&self.tip);
        }
        args.push("--");
        args.extend(paths);
        run(&self.dir, &args).await
    }

    /// The changed files, and whether there are more.
    async fn files(&self, base: &str) -> Result<(Vec<ChangedFile>, bool), String> {
        let states = self.compare(base, &["--name-status", "-z"], &[]).await?;
        let counts = self.compare(base, &["--numstat", "-z"], &[]).await?;
        let mut files = parse::files(&states.text, &counts.text);
        let mut cut = states.cut || counts.cut;
        if self.worktree {
            let listed = run(
                &self.dir,
                &["ls-files", "--others", "--exclude-standard", "-z"],
            )
            .await?;
            let mut new = listed.text.split_terminator('\0');
            for path in new.by_ref().take(MAX_UNTRACKED) {
                let added = (!names_secret(path))
                    .then(|| parse::lines_of(&self.dir.join(path)))
                    .flatten();
                files.push(ChangedFile {
                    path: path.to_owned(),
                    from: None,
                    state: FileState::Added,
                    added,
                    removed: added.map(|_| 0),
                });
            }
            cut |= listed.cut || new.next().is_some();
        }
        Ok((files, cut))
    }

    /// One file's diff; a file git does not track yet is compared with nothing.
    async fn diff(&self, base: &str, file: &ChangedFile) -> Result<git::Output, String> {
        let mut paths = vec![file.path.as_str()];
        paths.extend(file.from.as_deref());
        let mut tracked = self.compare(base, &["-U3"], &paths).await?;
        tracked.text = parse::without_secrets(&tracked.text);
        if !tracked.text.is_empty() || !self.worktree {
            return Ok(tracked);
        }
        let args = [
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "-U3",
            "--no-index",
        ];
        let mut args = args.to_vec();
        args.extend(["--", "/dev/null", &file.path]);
        run(&self.dir, &args).await
    }
}

impl Feature for Reader {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "changes.diff" => self.diff(request.params()?).await,
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }

    fn open(self: Arc<Self>, request: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move {
            if request.name == "changes.totals" {
                return self.watch_totals(push).await;
            }
            let Open { id, job_id } = request.params()?;
            self.watch_changes(&id, &job_id, push).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_work_is_read_once_and_running_work_when_something_is_new() {
        let start = Instant::now();
        let later = start + AT_LATEST;
        assert!(due(None, false, "done", start));
        assert!(!due(Some(("done", start)), false, "done", later));
        assert!(!due(Some(("run", start)), true, "run", start + EVERY));
        assert!(due(Some(("run", start)), true, "run|edit", start + EVERY));
        assert!(due(Some(("run", start)), true, "run", later));
    }
}
