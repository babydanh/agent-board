//! Disk and git reads of the full tree: the repos under a folder
//! (`folderRepos.listFolderRepos`), the main repo behind a linked worktree, the
//! changed files of a checkout, and the caches that keep them.

use std::collections::{HashMap, HashSet};
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;

use pa_protocol::messages::LedgerOverlapScan;
use tokio::sync::OnceCell;

use crate::ledger::constants::{DIFF_MAX_BYTES, DIFF_TIMEOUT, GIT_MAX_BYTES};
use crate::ledger::process::RunOptions;
use crate::ledger::text::{normalize_path, now_ms};
use crate::projects::paths;
use crate::projects::text::js_trim;

use super::TreeSource;

/// Checkouts of one repo whose change counts are read at once.
pub(crate) const CHANGED_FILES_CONCURRENCY: usize = 4;
/// Repos under a folder change rarely, and walking a large folder takes seconds.
const REPO_LIST_REUSE_MS: i64 = 60_000;
/// Change counts (2 git calls per dirty checkout) are re-read at most this often.
const CHANGED_FILES_REUSE_MS: i64 = 20_000;
/// New files whose lines are counted per checkout; the rest list as changed without a count.
const UNTRACKED_COUNT_LIMIT: usize = 200;
const NUMSTAT_OPTIONS: RunOptions<'static> = RunOptions {
    cwd: None,
    timeout: DIFF_TIMEOUT,
    ok_codes: &[0],
    max_bytes: DIFF_MAX_BYTES,
    env: &[],
};
const UNTRACKED_OPTIONS: RunOptions<'static> = RunOptions {
    max_bytes: GIT_MAX_BYTES,
    ..NUMSTAT_OPTIONS
};
const REPO_SCAN_DEPTH: usize = 3;
const MAX_REPOS: usize = 200;
/// Dot-directory that holds linked worktree checkouts, so it is scanned like any other.
const WORKTREES_DIR: &str = ".worktrees";
/// Dependency tree that never holds a repo the folder should list.
const SKIPPED_DIR: &str = "node_modules";

/// `FileChangeCount`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileChangeCount {
    pub(crate) path: String,
    pub(crate) additions: i64,
    pub(crate) deletions: i64,
}

/// A value being read or read lately, shared by every caller (`Reused`).
struct Reused<T> {
    at: i64,
    cell: Arc<OnceCell<T>>,
}

type ReuseMap<T> = Mutex<HashMap<String, Reused<T>>>;

/// The tree's caches: one per host process.
#[derive(Default)]
pub(crate) struct TreeCaches {
    repo_lists: ReuseMap<Vec<String>>,
    change_counts: ReuseMap<Vec<FileChangeCount>>,
    /// Session cwd (canonical key) to its main repo; `None` when it is no linked worktree. Stable, read once.
    worktree_mains: Mutex<HashMap<String, Option<String>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TreeCaches {
    /// `forgetChangeCounts`: after a change the user made, the next tree recounts changes.
    pub(crate) fn forget_change_counts(&self) {
        locked(&self.change_counts).clear();
    }

    pub(crate) async fn repo_list(&self, source: &dyn TreeSource, folder: &str) -> Vec<String> {
        if let Some(listed) = source.list_repos(folder) {
            return listed.await;
        }
        reuse(
            &self.repo_lists,
            paths::canonical_key(folder),
            REPO_LIST_REUSE_MS,
            || list_folder_repos(folder),
        )
        .await
    }

    pub(crate) async fn changed_files(
        &self,
        source: &dyn TreeSource,
        checkout: &str,
    ) -> Vec<FileChangeCount> {
        let key = paths::canonical_key(checkout);
        reuse(&self.change_counts, key, CHANGED_FILES_REUSE_MS, || {
            changed_files(source, checkout)
        })
        .await
    }
}

/// `reuse`: the value for `key`, loaded once and shared for `ttl_ms` (loads here never fail).
async fn reuse<T: Clone, F: Future<Output = T>>(
    cache: &ReuseMap<T>,
    key: String,
    ttl_ms: i64,
    load: impl FnOnce() -> F,
) -> T {
    let cell = {
        let mut map = locked(cache);
        let now = now_ms();
        match map.get(&key) {
            Some(hit) if now - hit.at < ttl_ms => Arc::clone(&hit.cell),
            _ => {
                let cell = Arc::new(OnceCell::new());
                map.insert(
                    key,
                    Reused {
                        at: now,
                        cell: Arc::clone(&cell),
                    },
                );
                cell
            }
        }
    };
    cell.get_or_init(load).await.clone()
}

/// `mapLimit`: runs `task` over `items` with at most `limit` in flight, keeping input order.
pub(crate) async fn map_limit<T, R, F: Future<Output = R>>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    mut task: impl FnMut(T) -> F,
) -> Vec<R> {
    let mut items = items.into_iter().enumerate();
    let mut results: Vec<Option<R>> = Vec::new();
    let mut running: Vec<(usize, Pin<Box<F>>)> = Vec::new();
    let mut exhausted = false;
    poll_fn(|cx| {
        loop {
            while !exhausted && running.len() < limit.max(1) {
                match items.next() {
                    Some((index, item)) => {
                        results.push(None);
                        running.push((index, Box::pin(task(item))));
                    }
                    None => exhausted = true,
                }
            }
            let before = running.len();
            running.retain_mut(|(index, future)| match future.as_mut().poll(cx) {
                Poll::Ready(value) => {
                    results[*index] = Some(value);
                    false
                }
                Poll::Pending => true,
            });
            if exhausted && running.is_empty() {
                return Poll::Ready(());
            }
            if running.len() == before {
                return Poll::Pending;
            }
        }
    })
    .await;
    results.into_iter().flatten().collect()
}

/// `Promise.all` over `items`: every task in flight at once.
pub(crate) async fn map_all<T, R, F: Future<Output = R>>(
    items: Vec<T>,
    task: impl FnMut(T) -> F,
) -> Vec<R> {
    let limit = items.len();
    map_limit(items, limit, task).await
}

fn is_scanned_directory(dir: &str) -> bool {
    let name = paths::basename(dir);
    name != SKIPPED_DIR && (!name.starts_with('.') || name == WORKTREES_DIR)
}

/// Child directories of `dir` (symbolic links not followed); none when it cannot be read.
async fn list_directories(dir: &str) -> Vec<String> {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return Vec::new();
    };
    let mut children = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        if entry.file_type().await.is_ok_and(|kind| kind.is_dir()) {
            children.push(paths::join(dir, &entry.file_name().to_string_lossy()));
        }
    }
    children
}

/// `listFolderRepos`: repos and worktrees under `root` (3 levels), canonical, sorted, at most 200.
pub(crate) async fn list_folder_repos(root: &str) -> Vec<String> {
    let mut repos: Vec<String> = Vec::new();
    let mut level = vec![root.to_owned()];
    for depth in 0..=REPO_SCAN_DEPTH {
        if level.is_empty() {
            break;
        }
        let mut next = Vec::new();
        for dir in &level {
            if tokio::fs::metadata(paths::join(dir, ".git")).await.is_ok() {
                let canonical = paths::canonicalize(dir).await;
                if !repos.contains(&canonical) {
                    repos.push(canonical);
                }
            }
            if depth < REPO_SCAN_DEPTH {
                next.extend(
                    list_directories(dir)
                        .await
                        .into_iter()
                        .filter(|child| is_scanned_directory(child)),
                );
            }
        }
        level = next;
    }
    repos.sort_by(|a, b| paths::js_cmp(a, b));
    repos.truncate(MAX_REPOS);
    repos
}

/// The `gitdir:` a `.git` file points at (`/^gitdir:\s*(.+)$/m`).
fn gitdir_of(text: &str) -> Option<String> {
    text.split(['\n', '\r', '\u{2028}', '\u{2029}'])
        .find_map(|line| {
            let rest = line.strip_prefix("gitdir:")?;
            (!rest.is_empty()).then(|| js_trim(rest).to_owned())
        })
}

/// `mainRepoOf`: a linked worktree gives its main repo; any other path stands for itself.
pub(crate) async fn main_repo_of(candidate: &str) -> String {
    let dot_git = paths::join(candidate, ".git");
    if !tokio::fs::metadata(&dot_git)
        .await
        .is_ok_and(|metadata| metadata.is_file())
    {
        return candidate.to_owned();
    }
    let Ok(bytes) = tokio::fs::read(&dot_git).await else {
        return candidate.to_owned();
    };
    let Some(admin) = gitdir_of(&String::from_utf8_lossy(&bytes)) else {
        return candidate.to_owned();
    };
    let worktrees_dir = paths::dirname(&paths::resolve_from(candidate, &admin));
    let dot_git_dir = paths::dirname(&worktrees_dir);
    if paths::basename(&worktrees_dir) == "worktrees" && paths::basename(&dot_git_dir) == ".git" {
        return paths::dirname(&dot_git_dir);
    }
    candidate.to_owned()
}

/// `mainRepos`: the main repos behind `candidates`, each once (keeping its first place, its latest spelling).
pub(crate) async fn main_repos(candidates: &[String]) -> Vec<String> {
    let mut mains: Vec<(String, String)> = Vec::new();
    for candidate in candidates {
        let main = main_repo_of(candidate).await;
        let key = paths::canonical_key(&main);
        match mains.iter_mut().find(|(known, _)| *known == key) {
            Some(slot) => slot.1 = main,
            None => mains.push((key, main)),
        }
    }
    mains.into_iter().map(|(_, main)| main).collect()
}

/// `placeWorktrees`: where the quick tree places each cwd that is a linked worktree (its main repo).
pub(crate) async fn place_worktrees(
    cwds: &[String],
    caches: &TreeCaches,
) -> HashMap<String, String> {
    let mut by_key: Vec<(String, String)> = Vec::new();
    for cwd in cwds {
        let key = paths::canonical_key(cwd);
        match by_key.iter_mut().find(|(known, _)| *known == key) {
            Some(slot) => slot.1.clone_from(cwd),
            None => by_key.push((key, cwd.clone())),
        }
    }
    let unread: Vec<(String, String)> = {
        let known = locked(&caches.worktree_mains);
        by_key
            .iter()
            .filter(|(key, _)| !known.contains_key(key))
            .cloned()
            .collect()
    };
    let read = map_limit(unread, CHANGED_FILES_CONCURRENCY, |(key, cwd)| async move {
        let main = main_repo_of(&cwd).await;
        (key, (main != cwd).then_some(main))
    })
    .await;
    let mut known = locked(&caches.worktree_mains);
    known.extend(read);
    by_key
        .into_iter()
        .filter_map(|(key, _)| known.get(&key).cloned().flatten().map(|main| (key, main)))
        .collect()
}

fn valid_relative_file(file: &str) -> bool {
    !file.is_empty()
        && !file.contains('\0')
        && !paths::is_absolute(file)
        && !file.split(['\\', '/']).any(|part| part == "..")
}

fn number_from_numstat(value: &str) -> i64 {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return 0;
    }
    value.parse().unwrap_or(0)
}

/// Changed files in insertion order; a file met again keeps its place and takes the new count.
#[derive(Default)]
struct ChangedFiles {
    files: Vec<FileChangeCount>,
    index: HashMap<String, usize>,
}

impl ChangedFiles {
    fn set(&mut self, file: FileChangeCount) {
        if let Some(&at) = self.index.get(&file.path) {
            self.files[at] = file;
            return;
        }
        self.index.insert(file.path.clone(), self.files.len());
        self.files.push(file);
    }
}

fn parse_numstat(stdout: &str, files: &mut ChangedFiles) {
    for record in stdout.split('\0').filter(|record| !record.is_empty()) {
        let fields: Vec<&str> = record.split('\t').collect();
        if fields.len() < 3 {
            continue;
        }
        let path = fields[2..].join("\t");
        if valid_relative_file(&path) {
            files.set(FileChangeCount {
                additions: number_from_numstat(fields[0]),
                deletions: number_from_numstat(fields[1]),
                path,
            });
        }
    }
}

/// `changedFiles`: tracked changes against HEAD, then new files counted from disk.
async fn changed_files(source: &dyn TreeSource, checkout: &str) -> Vec<FileChangeCount> {
    let tracked = source
        .git(
            checkout,
            &["diff", "--numstat", "-z", "--no-renames", "HEAD", "--"],
            &NUMSTAT_OPTIONS,
        )
        .await;
    if !tracked.ok || tracked.truncated {
        return Vec::new();
    }
    let mut files = ChangedFiles::default();
    parse_numstat(&tracked.stdout, &mut files);
    let untracked = source
        .git(
            checkout,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            &UNTRACKED_OPTIONS,
        )
        .await;
    if !untracked.ok || untracked.truncated {
        return files.files;
    }
    let fresh: Vec<&str> = untracked
        .stdout
        .split('\0')
        .filter(|file| valid_relative_file(file) && !files.index.contains_key(*file))
        .collect();
    // Counted in-process: one git spawn per new file made large worktrees take minutes.
    for (index, file) in fresh.into_iter().enumerate() {
        let additions = if index < UNTRACKED_COUNT_LIMIT {
            count_file_lines(&paths::join(checkout, file)).await
        } else {
            0
        };
        files.set(FileChangeCount {
            path: file.to_owned(),
            additions,
            deletions: 0,
        });
    }
    files.files
}

/// Lines a new file adds; 0 for binary, unreadable or oversized files.
async fn count_file_lines(file: &str) -> i64 {
    let Ok(metadata) = tokio::fs::metadata(file).await else {
        return 0;
    };
    if !metadata.is_file() || metadata.len() > u64::try_from(DIFF_MAX_BYTES).unwrap_or(u64::MAX) {
        return 0;
    }
    let Ok(content) = tokio::fs::read(file).await else {
        return 0;
    };
    if content.contains(&0) {
        return 0;
    }
    let lines = content.split(|&byte| byte == b'\n').count() - 1;
    let unterminated = content.last().is_some_and(|&byte| byte != b'\n');
    i64::try_from(lines + usize::from(unterminated)).unwrap_or(i64::MAX)
}

/// The worktrees a checkout overlaps with (ordered) and the files they both touch.
#[derive(Debug, Default)]
pub(crate) struct CheckoutOverlap {
    pub(crate) worktrees: Vec<String>,
    pub(crate) files: HashSet<String>,
}

/// `overlapForCheckout`.
pub(crate) fn overlap_for_checkout(checkout: &str, scans: &[LedgerOverlapScan]) -> CheckoutOverlap {
    let mut result = CheckoutOverlap::default();
    let key = paths::canonical_key(checkout);
    for pair in scans
        .iter()
        .flat_map(|scan| &scan.pairs)
        .filter(|pair| !pair.conflicts.is_empty())
    {
        let a = paths::canonical_key(&pair.a);
        if a != key && paths::canonical_key(&pair.b) != key {
            continue;
        }
        let other = normalize_path(if a == key { &pair.b } else { &pair.a });
        if !result.worktrees.contains(&other) {
            result.worktrees.push(other);
        }
        for conflict in &pair.conflicts {
            result
                .files
                .insert(paths::to_posix_separators(&conflict.file));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::test_support::TempDir;

    #[tokio::test]
    async fn map_limit_should_keep_input_order_with_few_in_flight() {
        let doubled = map_limit(vec![3_u64, 1, 2], 2, |value| async move {
            tokio::time::sleep(std::time::Duration::from_millis(value * 5)).await;
            value * 2
        })
        .await;
        assert_eq!(doubled, vec![6, 2, 4]);
    }

    #[tokio::test]
    async fn list_folder_repos_should_find_worktrees_and_skip_dot_and_dependency_folders() {
        let root = TempDir::new("folder-repos");
        for dir in [
            &["b", ".git"][..],
            &["a", ".git"],
            &["a", ".worktrees", "x", ".git"],
            &["node_modules", "m", ".git"],
            &[".cache", "c", ".git"],
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let base = paths::canonicalize(&root.path().to_string_lossy()).await;
        let repos = list_folder_repos(&base).await;
        let expected: Vec<String> = [&["a"][..], &["a", ".worktrees", "x"], &["b"]]
            .iter()
            .map(|parts| paths::join(&base, &parts.join(std::path::MAIN_SEPARATOR_STR)))
            .collect();
        assert_eq!(repos, expected);
    }

    #[test]
    fn numstat_should_skip_escaping_paths_and_count_binary_as_zero() {
        let mut files = ChangedFiles::default();
        parse_numstat("1\t2\ta.ts\0-\t-\tbin.png\x003\t0\t../x\0", &mut files);
        let counts: Vec<(&str, i64, i64)> = files
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.additions, file.deletions))
            .collect();
        assert_eq!(counts, vec![("a.ts", 1, 2), ("bin.png", 0, 0)]);
    }
}
