//! The tree of one repository, read on demand with git: every local branch and worktree, what it
//! grew from, how far it is from the base, and the files it changes.

use pa_orchestra::permission::names_secret;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::contract::tree::{Ask, Branch, Diff, File, Graph, OfFile};

use super::changes::git::run;
use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "tree",
    build: Some(build),
};

/// Branches, files of one branch and commits looked at: the answer must fit one frame.
const MAX_BRANCHES: usize = 40;
const MAX_FILES: usize = 60;
/// Bytes of all paths together, so the graph stays under one frame.
const MAX_PATHS: usize = 120 * 1024;
/// For the whole graph; each git command has its own cap too (2 MiB, 15 s).
const GRAPH_TIMEOUT: Duration = Duration::from_secs(15);
const SLOW: &str = "Kho quá lớn, đọc chưa xong";
const MAX_COMMITS: &str = "5000";
/// Bytes of one diff.
const MAX_DIFF: usize = 200 * 1024;
const BASES: [&str; 3] = ["main", "master", "trunk"];
const SECRET: &str = "Tệp bí mật, không hiển thị";
const NOT_THERE: &str = "Không có nhánh hay file này nữa";
const NO_BRANCH: &str = "Kho này chưa có nhánh nào";

fn build(_: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Tree)
}

struct Tree;

/// A branch or detached worktree before its details are read.
#[derive(Debug, Clone)]
struct Head {
    name: String,
    commit: String,
    worktree: Option<PathBuf>,
    detached: bool,
}

async fn text(dir: &Path, args: &[&str]) -> Result<String, String> {
    Ok(run(dir, args).await?.text)
}

/// The local branches, then the worktrees that are on none.
async fn heads(dir: &Path) -> Result<Vec<Head>, String> {
    let refs = text(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname:short) %(objectname)",
            "refs/heads",
        ],
    )
    .await?;
    let mut heads: Vec<Head> = refs
        .lines()
        .filter_map(|line| line.rsplit_once(' '))
        .map(|(name, commit)| Head {
            name: name.to_owned(),
            commit: commit.to_owned(),
            worktree: None,
            detached: false,
        })
        .collect();
    let list = text(dir, &["worktree", "list", "--porcelain"]).await?;
    for record in list.split("\n\n") {
        let value = |key: &str| record.lines().find_map(|line| line.strip_prefix(key));
        let (Some(folder), Some(commit)) = (value("worktree "), value("HEAD ")) else {
            continue;
        };
        let branch = value("branch refs/heads/");
        match heads.iter_mut().find(|head| Some(&*head.name) == branch) {
            Some(head) => head.worktree = Some(folder.into()),
            None => heads.push(Head {
                name: detached_name(commit, Path::new(folder), &heads),
                commit: commit.to_owned(),
                worktree: Some(folder.into()),
                detached: true,
            }),
        }
    }
    Ok(heads)
}

/// The short commit, with the folder's name when another worktree stands on the same one.
fn detached_name(commit: &str, folder: &Path, heads: &[Head]) -> String {
    let short: String = commit.chars().take(8).collect();
    if heads.iter().all(|head| head.name != short) {
        return short;
    }
    let folder = folder.file_name().unwrap_or_default().to_string_lossy();
    format!("{short} ({folder})")
}

/// The commit each commit came from first.
async fn first_parents(dir: &Path, heads: &[Head]) -> Result<HashMap<String, String>, String> {
    let mut args = vec!["log", "--topo-order", "--format=%H %P", "-n", MAX_COMMITS];
    args.extend(heads.iter().map(|head| head.commit.as_str()));
    let log = text(dir, &args).await?;
    let pairs = log.lines().filter_map(|line| {
        let mut words = line.split(' ');
        Some((words.next()?.to_owned(), words.next()?.to_owned()))
    });
    Ok(pairs.collect())
}

/// The nearest branch whose tip is behind this one's, else the base.
fn parent_of(
    head: &Head,
    heads: &[Head],
    base: &str,
    parents: &HashMap<String, String>,
) -> Option<String> {
    if head.name == base {
        return None;
    }
    // The base wins a shared commit, and is the parent of a branch that has not left it yet.
    let mut tips: HashMap<&str, &str> = HashMap::new();
    let mut others: Vec<&Head> = heads.iter().filter(|one| !one.detached).collect();
    others.sort_by_key(|one| one.name != base);
    for one in others {
        if one.name == base || one.commit != head.commit {
            tips.entry(one.commit.as_str()).or_insert(&one.name);
        }
    }
    let mut at = head.commit.as_str();
    let mut seen = HashSet::new();
    while seen.insert(at) {
        if let Some(name) = tips.get(at) {
            return Some((*name).to_owned());
        }
        let Some(next) = parents.get(at) else { break };
        at = next;
    }
    Some(base.to_owned())
}

/// `added removed path` of `diff --numstat`.
fn counted(line: &str) -> Option<File> {
    let mut fields = line.splitn(3, '\t');
    let added = fields.next()?.parse().unwrap_or(0);
    let removed = fields.next()?.parse().unwrap_or(0);
    let path = fields.next()?.to_owned();
    Some(File {
        path,
        added,
        removed,
        uncommitted: false,
    })
}

/// What a branch changes since it left the base, and what its worktree has not committed.
async fn files(dir: &Path, head: &Head, base: &str) -> Result<Vec<File>, String> {
    let range = format!("{base}...{}", head.commit);
    let committed = text(dir, &["diff", "--numstat", "--no-renames", &range, "--"]).await?;
    let mut files: Vec<File> = committed.lines().filter_map(counted).collect();
    let Some(worktree) = &head.worktree else {
        return Ok(files);
    };
    let args = [
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
    ];
    // A worktree whose folder is gone has nothing uncommitted to show.
    let status = text(worktree, &args).await.unwrap_or_default();
    for path in status.split('\0').filter_map(|entry| entry.get(3..)) {
        match files.iter_mut().find(|file| file.path == path) {
            Some(file) => file.uncommitted = true,
            None => files.push(File {
                path: path.to_owned(),
                added: 0,
                removed: 0,
                uncommitted: true,
            }),
        }
    }
    Ok(files)
}

fn base_of(heads: &[Head]) -> Option<&Head> {
    let named = BASES
        .iter()
        .find_map(|name| heads.iter().find(|head| head.name == *name));
    named.or_else(|| heads.first())
}

/// The commit a branch is read against: its parent's, so a limb carries only its own files. A
/// parent the base has passed (merged long ago, or the base merged in since) would count the
/// base's files as the branch's, so there the base is nearer.
async fn from_of<'a>(
    dir: &Path,
    head: &Head,
    parent: Option<&str>,
    heads: &'a [Head],
    base: &'a Head,
) -> Result<&'a str, String> {
    let named = |name| heads.iter().find(|one| !one.detached && one.name == name);
    let Some(parent) = parent.and_then(named) else {
        return Ok(&base.commit);
    };
    let met = async |a: &str, b: &str| {
        let out = text(dir, &["merge-base", a, b]).await?;
        Ok::<_, String>(out.trim().to_owned())
    };
    let left = met(&parent.commit, &head.commit).await?;
    let passed = met(&left, &met(&base.commit, &head.commit).await?).await? == left;
    Ok(if passed { &base.commit } else { &parent.commit })
}

async fn branch(dir: &Path, head: &Head, base: &Head, from: &str) -> Result<Branch, String> {
    let range = format!("{}...{}", base.commit, head.commit);
    let counts = text(dir, &["rev-list", "--left-right", "--count", &range]).await?;
    let mut counts = counts.split_whitespace().map(|n| n.parse().unwrap_or(0));
    let (behind, ahead) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));
    let mut files = files(dir, head, from).await?;
    let more = files.len().saturating_sub(MAX_FILES);
    files.truncate(MAX_FILES);
    Ok(Branch {
        name: head.name.clone(),
        parent: None,
        worktree: head
            .worktree
            .as_ref()
            .map(|w| w.to_string_lossy().into_owned()),
        detached: head.detached,
        ahead,
        behind,
        merged: ahead == 0 && head.name != base.name,
        files,
        more: u32::try_from(more).unwrap_or(u32::MAX),
    })
}

/// Leaves out the files whose paths no longer fit.
fn fit(branch: &mut Branch, room: &mut usize) {
    let mut kept = 0;
    while let Some(file) = branch.files.get(kept)
        && file.path.len() <= *room
    {
        *room -= file.path.len();
        kept += 1;
    }
    let left = branch.files.len() - kept;
    branch.more = branch
        .more
        .saturating_add(u32::try_from(left).unwrap_or(u32::MAX));
    branch.files.truncate(kept);
}

/// The branches the tree draws, the base first; and how many it leaves out. A diff is asked of
/// the same ones, so both read a branch against the same parent.
async fn listed(dir: &Path) -> Result<(Vec<Head>, Head, usize), String> {
    let mut heads = heads(dir).await?;
    let base = base_of(&heads).cloned().ok_or(NO_BRANCH)?;
    // The base and what is checked out come before the branches nobody is on.
    heads.sort_by_key(|head| (head.name != base.name, head.worktree.is_none()));
    let more = heads.len().saturating_sub(MAX_BRANCHES);
    heads.truncate(MAX_BRANCHES);
    Ok((heads, base, more))
}

pub(super) async fn graph(dir: &Path) -> Result<Graph, String> {
    let (heads, base, more) = listed(dir).await?;
    let parents = first_parents(dir, &heads).await?;
    let mut branches = Vec::new();
    let mut room = MAX_PATHS;
    for head in &heads {
        let parent = parent_of(head, &heads, &base.name, &parents);
        let from = from_of(dir, head, parent.as_deref(), &heads, &base).await?;
        let mut found = branch(dir, head, &base, from).await?;
        found.parent = parent;
        fit(&mut found, &mut room);
        branches.push(found);
    }
    Ok(Graph {
        base: base.name,
        branches,
        more: u32::try_from(more).unwrap_or(u32::MAX),
    })
}

/// The diff of a file the graph lists, on a branch it lists: nothing else can be asked for.
pub(super) async fn diff(ask: &OfFile) -> Result<Diff, String> {
    let dir = Path::new(&ask.folder);
    let (heads, base, _) = listed(dir).await?;
    let head = heads
        .iter()
        .find(|head| head.name == ask.branch)
        .ok_or(NOT_THERE)?;
    let parents = first_parents(dir, &heads).await?;
    let parent = parent_of(head, &heads, &base.name, &parents);
    let from = from_of(dir, head, parent.as_deref(), &heads, &base).await?;
    let files = files(dir, head, from).await?;
    let file = files
        .iter()
        .find(|file| file.path == ask.path)
        .ok_or(NOT_THERE)?;
    if names_secret(&file.path) {
        return Err(SECRET.to_owned());
    }
    let range = format!("{from}...{}", head.commit);
    let plain = ["diff", "--no-color", "--no-ext-diff", "--no-textconv"];
    let (dir, rest): (&Path, &[&str]) = match &head.worktree {
        // With what is not committed, against the point the branch left its parent.
        Some(worktree) if file.uncommitted => (worktree, &["--merge-base", from]),
        _ => (dir, &[&range]),
    };
    let args = [&plain[..], rest, &["--", &ask.path]].concat();
    let mut out = run(dir, &args).await?;
    if out.text.is_empty() && file.uncommitted {
        // A file git does not know yet.
        let args = [&plain[..], &["--no-index", "--", "/dev/null", &ask.path]].concat();
        out = run(dir, &args).await?;
    }
    let cut = out.cut || out.text.len() > MAX_DIFF;
    let end = out.text.floor_char_boundary(MAX_DIFF.min(out.text.len()));
    out.text.truncate(end);
    Ok(Diff {
        diff: out.text,
        cut,
    })
}

impl Feature for Tree {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "tree.graph" => {
                    let ask: Ask = request.params()?;
                    let read = tokio::time::timeout(GRAPH_TIMEOUT, graph(Path::new(&ask.folder)));
                    data(read.await.map_err(|_| SLOW)??)
                }
                "tree.diff" => data(diff(&request.params()?).await?),
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::machines::tests::git;
    use super::*;

    fn paths(branch: &Branch) -> Vec<&str> {
        branch.files.iter().map(|file| file.path.as_str()).collect()
    }

    #[tokio::test]
    async fn branches_hang_from_what_they_grew_from_with_their_files() {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-tree-{id}"));
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let write = |dir: &Path, name: &str| std::fs::write(dir.join(name), "1\n2\n").unwrap();
        let commit = |name: &str| {
            write(&work, name);
            git(&work, &["add", name]);
            git(&work, &["commit", "-qm", name]);
        };
        git(&work, &["init", "-q", "-b", "main"]);
        commit("base.txt");
        git(&work, &["checkout", "-q", "-b", "first"]);
        commit("a.txt");
        git(&work, &["checkout", "-q", "-b", "on-first"]);
        commit("b.txt");
        git(&work, &["checkout", "-q", "main"]);
        git(&work, &["checkout", "-q", "-b", "done"]);
        commit("done.txt");
        git(&work, &["checkout", "-q", "main"]);
        git(&work, &["merge", "-q", "--no-ff", "done", "-m", "merge"]);
        git(&work, &["branch", "fresh"]);
        let side = root.join("side");
        git(
            &work,
            &["worktree", "add", "-q", side.to_str().unwrap(), "first"],
        );
        write(&side, "new.txt");
        let loose = root.join("loose");
        git(
            &work,
            &["worktree", "add", "-q", "--detach", loose.to_str().unwrap()],
        );

        let twin = root.join("twin");
        git(
            &work,
            &["worktree", "add", "-q", "--detach", twin.to_str().unwrap()],
        );

        let graph = graph(&work).await.unwrap();
        let by = |name: &str| graph.branches.iter().find(|b| b.name == name).unwrap();
        assert_eq!(graph.base, "main");
        assert_eq!(by("main").parent, None);
        assert_eq!(by("on-first").parent.as_deref(), Some("first"));
        assert_eq!(by("first").parent.as_deref(), Some("main"));
        assert_eq!(by("fresh").parent.as_deref(), Some("main"));
        assert!(by("done").merged && !by("first").merged);
        assert!(by("done").worktree.is_none());
        assert_eq!((by("first").ahead, by("first").behind), (1, 2));
        let files: Vec<(&str, bool)> = by("first")
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.uncommitted))
            .collect();
        assert_eq!(files, [("a.txt", false), ("new.txt", true)]);
        let own = paths(by("on-first"));
        assert_eq!(own, ["b.txt"], "only what it added since its parent");
        assert!(
            graph
                .branches
                .iter()
                .any(|b| b.detached && b.worktree.is_some())
        );
        let loose = graph.branches.iter().filter(|b| b.detached);
        let names: Vec<&str> = loose.map(|b| b.name.as_str()).collect();
        assert_eq!(names.len(), 2);
        assert_ne!(names[0], names[1], "two worktrees on one commit");

        let ask = |branch: &str, path: &str| OfFile {
            folder: work.to_string_lossy().into_owned(),
            branch: branch.to_owned(),
            path: path.to_owned(),
        };
        assert!(
            diff(&ask("on-first", "b.txt"))
                .await
                .unwrap()
                .diff
                .contains("+2")
        );
        assert!(
            diff(&ask("first", "new.txt"))
                .await
                .unwrap()
                .diff
                .contains("+2")
        );
        assert!(diff(&ask("first", "base.txt")).await.is_err(), "not listed");
        assert!(
            diff(&ask("on-first", "a.txt")).await.is_err(),
            "its parent's"
        );
        write(&side, ".env");
        assert_eq!(diff(&ask("first", ".env")).await.unwrap_err(), SECRET);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_leaf_opens_when_the_parent_is_past_the_most_branches_drawn() {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-tree-{id}"));
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let commit = |name: &str| {
            std::fs::write(work.join(name), "1\n").unwrap();
            git(&work, &["add", name]);
            git(&work, &["commit", "-qm", name]);
        };
        git(&work, &["init", "-q", "-b", "main"]);
        commit("base.txt");
        for at in 0..MAX_BRANCHES {
            git(&work, &["branch", &format!("m{at:02}")]);
        }
        git(&work, &["checkout", "-q", "-b", "zz-parent"]);
        commit("parent.txt");
        git(&work, &["checkout", "-q", "-b", "child"]);
        commit("child.txt");
        git(&work, &["checkout", "-q", "main"]);
        let side = root.join("side");
        git(
            &work,
            &["worktree", "add", "-q", side.to_str().unwrap(), "child"],
        );

        let graph = graph(&work).await.unwrap();
        let child = graph.branches.iter().find(|b| b.name == "child").unwrap();
        for path in paths(child) {
            let ask = OfFile {
                folder: work.to_string_lossy().into_owned(),
                branch: "child".to_owned(),
                path: path.to_owned(),
            };
            assert!(
                diff(&ask).await.is_ok(),
                "{path} is drawn and cannot be opened"
            );
        }
        assert!(graph.branches.iter().all(|b| b.name != "zz-parent"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_branch_past_an_old_merged_one_is_read_against_the_base() {
        let id = pa_os::system::random_uuid().unwrap();
        let work = std::env::temp_dir().join(format!("pa-tree-{id}"));
        std::fs::create_dir_all(&work).unwrap();
        let commit = |name: &str| {
            std::fs::write(work.join(name), "1\n").unwrap();
            git(&work, &["add", name]);
            git(&work, &["commit", "-qm", name]);
        };
        git(&work, &["init", "-q", "-b", "main"]);
        commit("base.txt");
        git(&work, &["branch", "old"]);
        commit("main-since.txt");
        git(&work, &["checkout", "-q", "-b", "feature"]);
        commit("own.txt");
        git(&work, &["checkout", "-q", "main"]);
        commit("main-later.txt");

        let graph = graph(&work).await.unwrap();
        let feature = graph.branches.iter().find(|b| b.name == "feature").unwrap();
        assert_eq!(paths(feature), ["own.txt"]);
        std::fs::remove_dir_all(work).unwrap();
    }
}
