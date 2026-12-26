//! Git reads for the ledger (`git.ts`): worktree list, dirty files,
//! ahead/behind, merge state, upstream and last commit. Every command runs as
//! `git --no-optional-locks -C <cwd>`, so reading never takes an index lock.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use pa_protocol::messages::LedgerDirtyFile;
use serde::Serialize;

use super::constants::{
    GIT_ERROR_PREFIX, GIT_MAX_BYTES, GIT_PROBLEM_BASE, GIT_PROBLEM_LAST_COMMIT, GIT_PROBLEM_STATUS,
    GIT_PROBLEM_UPSTREAM, GIT_TIMEOUT, OVERLAP_BASE, SHORT_SHA_LENGTH,
};
use super::process::{RunOptions, RunResult, run};
use super::text::{basename, format_time, normalize_path, parse_iso};

/// The git program and its leading arguments.
#[derive(Debug, Clone)]
pub(crate) struct Git {
    pub(crate) program: Vec<String>,
    seen: Seen,
}

/// By checkout path: the history read last, and the state of the repository it was read at.
type Seen = Arc<Mutex<HashMap<String, (String, History)>>>;

/// What a checkout's commits and refs alone decide: the same state gives the same answers.
#[derive(Debug, Clone, Default)]
struct History {
    ahead_behind: Option<(i64, i64)>,
    merged: bool,
    has_upstream: bool,
    unpushed: Option<i64>,
    commit: Option<(String, Option<String>)>,
    /// What git would not say; the same refs get the same refusal.
    problems: Vec<&'static str>,
}

impl Git {
    pub(crate) fn new(program: Vec<String>) -> Self {
        Self {
            program,
            seen: Seen::default(),
        }
    }

    /// `git --no-optional-locks -C cwd args…`.
    pub(crate) async fn run(
        &self,
        cwd: &str,
        args: &[&str],
        options: &RunOptions<'_>,
    ) -> RunResult {
        let mut full = vec![
            "--no-optional-locks".to_owned(),
            "-C".to_owned(),
            cwd.to_owned(),
        ];
        full.extend(args.iter().map(|arg| (*arg).to_owned()));
        run(&self.program, &full, options).await
    }
}

pub(crate) const READ_OPTIONS: RunOptions<'static> = RunOptions {
    cwd: None,
    timeout: GIT_TIMEOUT,
    ok_codes: &[0],
    max_bytes: GIT_MAX_BYTES,
    env: &[],
};
/// `merge-base --is-ancestor` exits 1 for "not an ancestor": a valid answer.
const ANCESTOR_OPTIONS: RunOptions<'static> = RunOptions {
    ok_codes: &[0, 1],
    ..READ_OPTIONS
};
/// `@{u}` without an upstream exits 128: a valid "no upstream" answer.
const UPSTREAM_OPTIONS: RunOptions<'static> = RunOptions {
    ok_codes: &[0, 128],
    ..READ_OPTIONS
};

/// One checkout as the board shows it, before session attribution.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorktreeState {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) branch: Option<String>,
    pub(crate) head: String,
    pub(crate) is_main: bool,
    pub(crate) ahead: i64,
    pub(crate) behind: i64,
    pub(crate) dirty_count: i64,
    pub(crate) dirty_files: Vec<LedgerDirtyFile>,
    pub(crate) merged: bool,
    pub(crate) has_upstream: bool,
    pub(crate) unpushed: Option<i64>,
    pub(crate) last_commit_subject: String,
    pub(crate) last_commit_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) git_error: Option<String>,
}

/// `GitRepoScan`: a repo toplevel with its checkouts, or a folder that is none.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum RepoScan {
    Repo { worktrees: Vec<WorktreeState> },
    NotRepo,
}

/// One record of `git worktree list --porcelain`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct WorktreeEntry {
    pub(crate) path: String,
    pub(crate) head: String,
    pub(crate) branch: Option<String>,
    pub(crate) bare: bool,
    pub(crate) detached: bool,
    pub(crate) prunable: bool,
}

/// Parses `git worktree list --porcelain`; blank lines separate records.
pub(crate) fn parse_worktree_list(stdout: &str) -> Vec<WorktreeEntry> {
    let mut entries = Vec::new();
    let mut draft: Option<WorktreeEntry> = None;
    for line in stdout.split('\n') {
        let text = line.strip_suffix('\r').unwrap_or(line);
        if text.is_empty() {
            entries.extend(draft.take());
            continue;
        }
        let (key, value) = text.split_once(' ').unwrap_or((text, ""));
        if key == "worktree" {
            entries.extend(draft.take());
            draft = Some(WorktreeEntry {
                path: normalize_path(value),
                ..WorktreeEntry::default()
            });
            continue;
        }
        let Some(entry) = draft.as_mut() else {
            continue;
        };
        match key {
            "HEAD" => value.clone_into(&mut entry.head),
            "branch" => {
                entry.branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_owned(),
                );
            }
            "detached" => entry.detached = true,
            "bare" => entry.bare = true,
            "prunable" => entry.prunable = true,
            _ => {}
        }
    }
    entries.extend(draft);
    entries
}

/// Parses `git status --porcelain=v1 -z --no-renames`: records are `XY<space>path<NUL>`.
pub(crate) fn parse_status_z(stdout: &str) -> Vec<LedgerDirtyFile> {
    stdout
        .split('\0')
        .filter(|record| {
            record.len() >= 4 && record.is_char_boundary(2) && record.is_char_boundary(3)
        })
        .map(|record| LedgerDirtyFile {
            status: record[..2].trim().to_owned(),
            path: record[3..].to_owned(),
        })
        .collect()
}

fn digits(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Parses `rev-list --left-right --count A...B`: "<only in A>\t<only in B>" as (behind, ahead).
pub(crate) fn parse_ahead_behind(stdout: &str) -> Option<(i64, i64)> {
    let mut parts = stdout.split_whitespace();
    let behind = digits(parts.next()?)?;
    let ahead = digits(parts.next()?)?;
    parts.next().is_none().then_some((behind, ahead))
}

/// Parses `rev-list --count A..B`: one number.
pub(crate) fn parse_count(stdout: &str) -> Option<i64> {
    digits(stdout.trim())
}

/// Parses `log -1 --format=%s%x00%cI`: the subject, and the commit time in ledger local time.
pub(crate) fn parse_last_commit(stdout: &str) -> Option<(String, Option<String>)> {
    let (subject, time) = stdout.split_once('\0')?;
    Some((subject.to_owned(), parse_iso(time.trim()).map(format_time)))
}

/// Reads one repo folder. Only a folder that is itself a git toplevel is scanned.
pub(crate) async fn read_repo(git: &Git, repo: &str) -> RepoScan {
    // An empty prefix means the folder is the toplevel; comparing printed paths fails on
    // junctions and drive-letter aliases, where git prints the physical path instead.
    let prefix = git
        .run(repo, &["rev-parse", "--show-prefix"], &READ_OPTIONS)
        .await;
    if !prefix.ok || !prefix.stdout.trim().is_empty() {
        return RepoScan::NotRepo;
    }
    let list = git
        .run(repo, &["worktree", "list", "--porcelain"], &READ_OPTIONS)
        .await;
    if !list.ok {
        return RepoScan::NotRepo;
    }
    let refs = git
        .run(
            repo,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname) %(upstream)",
                "refs/heads",
                "refs/remotes",
            ],
            &READ_OPTIONS,
        )
        .await;
    let mut worktrees = Vec::new();
    for (index, entry) in parse_worktree_list(&list.stdout).into_iter().enumerate() {
        // Bare and prunable entries have no checkout to read.
        if entry.bare || entry.prunable {
            continue;
        }
        let state = format!("{} {:?}\n{}", entry.head, entry.branch, refs.stdout);
        let state = refs.ok.then_some(state);
        worktrees.push(read_worktree(git, entry, index == 0, state).await);
    }
    RepoScan::Repo { worktrees }
}

/// Whether HEAD has an upstream, and the commits on HEAD it lacks: work that exists only on
/// this machine. A count git would not give adds a problem.
async fn read_upstream(
    git: &Git,
    cwd: &str,
    problems: &mut Vec<&'static str>,
) -> (bool, Option<i64>, bool) {
    let upstream = git
        .run(
            cwd,
            &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
            &UPSTREAM_OPTIONS,
        )
        .await;
    if !(upstream.ok && upstream.code == Some(0)) {
        return (false, None, upstream.code.is_some());
    }
    let run = git
        .run(cwd, &["rev-list", "--count", "@{u}..HEAD"], &READ_OPTIONS)
        .await;
    let count = if run.ok {
        parse_count(&run.stdout)
    } else {
        None
    };
    if count.is_none() {
        problems.push(GIT_PROBLEM_UPSTREAM);
    }
    (true, count, run.code.is_some())
}

impl Git {
    /// Read again only when the commits or refs moved; a command that did not end is not kept.
    async fn history(&self, cwd: &str, state: Option<String>) -> History {
        if let Some(history) = self.kept(cwd, state.as_deref()) {
            return history;
        }
        let (history, ended) = read_history(self, cwd).await;
        if let (Some(state), true) = (state, ended) {
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.insert(cwd.to_owned(), (state, history.clone()));
        }
        history
    }

    fn kept(&self, cwd: &str, state: Option<&str>) -> Option<History> {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = seen.get(cwd).filter(|(at, _)| Some(at.as_str()) == state)?;
        Some(kept.1.clone())
    }
}

async fn read_history(git: &Git, cwd: &str) -> (History, bool) {
    let mut problems = Vec::new();
    let range = format!("{OVERLAP_BASE}...HEAD");
    let counts = git
        .run(
            cwd,
            &["rev-list", "--left-right", "--count", &range],
            &READ_OPTIONS,
        )
        .await;
    let ahead_behind = if counts.ok {
        parse_ahead_behind(&counts.stdout)
    } else {
        None
    };
    if ahead_behind.is_none() {
        problems.push(GIT_PROBLEM_BASE);
    }
    let ancestor = git
        .run(
            cwd,
            &["merge-base", "--is-ancestor", "HEAD", OVERLAP_BASE],
            &ANCESTOR_OPTIONS,
        )
        .await;
    if !ancestor.ok {
        problems.push(GIT_PROBLEM_BASE);
    }
    let (has_upstream, unpushed, asked) = read_upstream(git, cwd, &mut problems).await;

    let log = git
        .run(cwd, &["log", "-1", "--format=%s%x00%cI"], &READ_OPTIONS)
        .await;
    let commit = if log.ok {
        parse_last_commit(&log.stdout)
    } else {
        None
    };
    if commit.is_none() {
        problems.push(GIT_PROBLEM_LAST_COMMIT);
    }
    let ended = [counts.code, ancestor.code, log.code]
        .iter()
        .all(Option::is_some)
        && asked;
    let history = History {
        ahead_behind,
        merged: ancestor.ok && ancestor.code == Some(0),
        has_upstream,
        unpushed,
        commit,
        problems,
    };
    (history, ended)
}

async fn read_worktree(
    git: &Git,
    entry: WorktreeEntry,
    is_main: bool,
    state: Option<String>,
) -> WorktreeState {
    let cwd = entry.path.as_str();
    let mut problems: Vec<&str> = Vec::new();
    let status = git
        .run(
            cwd,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=normal",
                "--no-renames",
            ],
            &READ_OPTIONS,
        )
        .await;
    if !status.ok {
        problems.push(GIT_PROBLEM_STATUS);
    }
    let dirty_files = if status.ok {
        parse_status_z(&status.stdout)
    } else {
        Vec::new()
    };
    let history = git.history(cwd, state).await;
    problems.extend(&history.problems);
    let mut unique: Vec<&str> = Vec::new();
    for problem in problems {
        if !unique.contains(&problem) {
            unique.push(problem);
        }
    }
    let (subject, committed_at) = history.commit.unwrap_or_default();
    WorktreeState {
        name: basename(&entry.path),
        head: entry.head.chars().take(SHORT_SHA_LENGTH).collect(),
        is_main,
        ahead: history.ahead_behind.map_or(0, |(_, ahead)| ahead),
        behind: history.ahead_behind.map_or(0, |(behind, _)| behind),
        dirty_count: i64::try_from(dirty_files.len()).unwrap_or(i64::MAX),
        dirty_files,
        merged: history.merged,
        has_upstream: history.has_upstream,
        unpushed: history.unpushed,
        last_commit_subject: subject,
        last_commit_at: committed_at,
        git_error: (!unique.is_empty())
            .then(|| format!("{GIT_ERROR_PREFIX} {}.", unique.join(", "))),
        branch: entry.branch,
        path: entry.path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_list_should_read_each_record() {
        let text = "worktree C:\\r\nHEAD abc\nbranch refs/heads/main\n\nworktree C:/r-wt\nHEAD def\ndetached\n";
        let entries = parse_worktree_list(text);
        assert_eq!(
            entries
                .iter()
                .map(|e| (e.path.as_str(), e.branch.as_deref(), e.detached))
                .collect::<Vec<_>>(),
            vec![("C:/r", Some("main"), false), ("C:/r-wt", None, true)]
        );
    }

    #[test]
    fn status_should_split_nul_records() {
        let files = parse_status_z(" M src/a.ts\0?? new.txt\0");
        assert_eq!(
            files
                .iter()
                .map(|f| (f.status.as_str(), f.path.as_str()))
                .collect::<Vec<_>>(),
            vec![("M", "src/a.ts"), ("??", "new.txt")]
        );
    }

    #[test]
    fn ahead_behind_should_read_left_then_right() {
        assert_eq!(parse_ahead_behind("1\t2\n"), Some((1, 2)));
    }

    #[test]
    fn ahead_behind_should_refuse_other_text() {
        assert_eq!(parse_ahead_behind("fatal"), None);
    }

    #[test]
    fn last_commit_should_need_the_separator() {
        assert_eq!(parse_last_commit("subject only"), None);
    }

    #[test]
    fn last_commit_should_keep_the_subject_of_an_unreadable_time() {
        assert_eq!(parse_last_commit("s\0nope"), Some(("s".to_owned(), None)));
    }

    #[test]
    fn a_scan_should_serialize_with_its_kind() {
        let json = serde_json::to_value(RepoScan::NotRepo).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "not-repo" }));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_checkout_whose_commits_did_not_move_is_read_with_one_status() {
        let root = std::env::temp_dir().join(format!("pa-scan-{}", std::process::id()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let dir = repo.to_str().unwrap().to_owned();
        let real = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "{args:?}");
        };
        real(&["init", "-q", "-b", "main"]);
        real(&["commit", "-q", "--allow-empty", "-m", "one"]);
        let log = root.join("calls");
        let script = root.join("git.sh");
        let body = format!("echo \"$4\" >> '{}'\nexec git \"$@\"\n", log.display());
        std::fs::write(&script, body).unwrap();
        let git = Git::new(vec!["/bin/sh".to_owned(), script.display().to_string()]);
        let calls = || {
            let said = std::fs::read_to_string(&log).unwrap_or_default();
            std::fs::write(&log, "").unwrap();
            said.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        let first = read_repo(&git, &dir).await;
        calls();
        assert_eq!(read_repo(&git, &dir).await, first);
        assert_eq!(calls(), ["rev-parse", "worktree", "for-each-ref", "status"]);
        real(&["commit", "-q", "--allow-empty", "-m", "two"]);
        let RepoScan::Repo { worktrees } = read_repo(&git, &dir).await else {
            panic!("not a repo")
        };
        assert_eq!(worktrees[0].last_commit_subject, "two");
        assert!(calls().len() > 4);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_upstream_question_that_did_not_end_is_asked_again() {
        let root = std::env::temp_dir().join(format!("pa-upstream-{}", std::process::id()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let dir = repo.to_str().unwrap().to_owned();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["commit", "-q", "--allow-empty", "-m", "one"],
            &["branch", "base"],
            &["branch", "-q", "-u", "base"],
        ] {
            let done = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "{args:?}");
        }
        // The first count of what is not pushed dies before it answers.
        let script = root.join("git.sh");
        let flag = root.join("died");
        let body = format!(
            "case \"$*\" in *'@{{u}}..HEAD'*) [ -e '{0}' ] || {{ : > '{0}'; kill -9 $$; }};; esac\nexec git \"$@\"\n",
            flag.display()
        );
        std::fs::write(&script, body).unwrap();
        let git = Git::new(vec!["/bin/sh".to_owned(), script.display().to_string()]);
        read_repo(&git, &dir).await;
        let RepoScan::Repo { worktrees } = read_repo(&git, &dir).await else {
            panic!("not a repo")
        };
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(worktrees[0].unpushed, Some(0), "{:?}", worktrees[0]);
    }
}
