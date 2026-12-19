//! Merge-lane conflict briefs (`mergeBlocks.ts`): the newest brief per branch
//! in `<git common dir>/merge-lane/conflict-<branch>-<YYYYMMDD-HHMMSS>.md` from
//! the last seven days. A repo's common dir is asked once; a folder's briefs
//! are read again only when its modification time changes.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use pa_protocol::messages::LedgerMergeBlock;
use regex::Regex;

use super::git::{Git, READ_OPTIONS};
use super::text::{iso_time, locale_cmp};

const SEVEN_DAYS_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Briefs read per folder, newest names first; more than that is not a brief folder.
const BRIEFS_MAX: usize = 1_000;
const BRIEF_MAX_BYTES: u64 = 1024 * 1024;

#[expect(clippy::unwrap_used, reason = "fixed patterns, checked by the tests")]
static CONFLICT_FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^conflict-.+-(\d{8}-\d{6})\.md$").unwrap());
#[expect(clippy::unwrap_used, reason = "fixed patterns, checked by the tests")]
static BRANCH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^# Xung dot khi rebase `([^`]+)` len ").unwrap());

/// A brief with the time it names, in epoch ms.
#[derive(Debug, Clone)]
struct Brief {
    block: LedgerMergeBlock,
    at_ms: i64,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    directory: PathBuf,
    modified: Option<SystemTime>,
    briefs: Vec<Brief>,
}

/// What the cache knows of a repo's common git dir.
pub(crate) enum CommonDir {
    /// Git has not answered yet: ask it.
    Unknown,
    /// Git's answer (`None`: the repo has no common dir).
    Known(Option<PathBuf>),
}

/// Per repo: its common git dir (once git answered) and its last read briefs.
#[derive(Debug, Default)]
pub(crate) struct MergeBlockCache {
    common_dirs: HashMap<String, Option<PathBuf>>,
    cache: HashMap<String, CacheEntry>,
}

/// Asks git for the common dir of `repo`: the resolved dir, or the `.git` folder fallback, and
/// whether git answered (only an answer is kept).
pub(crate) async fn ask_common_dir(git: &Git, repo: &str) -> (Option<PathBuf>, bool) {
    let result = git
        .run(repo, &["rev-parse", "--git-common-dir"], &READ_OPTIONS)
        .await;
    let printed = result.stdout.trim();
    let dir = if result.ok && !printed.is_empty() {
        Some(resolve(repo, printed))
    } else {
        fallback_common_dir(repo)
    };
    (dir, result.ok)
}

impl MergeBlockCache {
    pub(crate) fn remember_common_dir(&mut self, repo: &str, dir: Option<PathBuf>) {
        self.common_dirs.insert(repo.to_lowercase(), dir);
    }

    pub(crate) fn common_dir(&self, repo: &str) -> CommonDir {
        self.common_dirs
            .get(&repo.to_lowercase())
            .map_or(CommonDir::Unknown, |dir| CommonDir::Known(dir.clone()))
    }

    /// The blocks of `repo` whose common dir is `common_dir`, reading briefs only when needed.
    pub(crate) fn read(
        &mut self,
        repo: &str,
        common_dir: Option<&Path>,
        now_ms: i64,
    ) -> Vec<LedgerMergeBlock> {
        let Some(common_dir) = common_dir else {
            return Vec::new();
        };
        let key = repo.to_lowercase();
        let directory = common_dir.join("merge-lane");
        let modified = std::fs::metadata(&directory)
            .and_then(|meta| meta.modified())
            .ok();
        let recent =
            |brief: &&Brief| now_ms - brief.at_ms <= SEVEN_DAYS_MS && brief.at_ms <= now_ms;
        if let Some(cached) = self.cache.get(&key)
            && cached.directory == directory
            && cached.modified == modified
        {
            return cached
                .briefs
                .iter()
                .filter(recent)
                .map(|brief| brief.block.clone())
                .collect();
        }
        let briefs = if modified.is_none() {
            Vec::new()
        } else {
            read_briefs(&directory, repo, now_ms)
        };
        let blocks = briefs.iter().map(|brief| brief.block.clone()).collect();
        self.cache.insert(
            key,
            CacheEntry {
                directory,
                modified,
                briefs,
            },
        );
        blocks
    }
}

fn read_briefs(directory: &Path, repo: &str, now_ms: i64) -> Vec<Brief> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut newest: HashMap<String, Brief> = HashMap::new();
    for (stamp, name) in newest_brief_names(entries) {
        let Some(at_ms) = local_stamp(&stamp) else {
            continue;
        };
        if now_ms - at_ms > SEVEN_DAYS_MS || at_ms > now_ms {
            continue;
        }
        let brief_path = directory.join(&name);
        let Some(content) = read_capped(&brief_path) else {
            continue;
        };
        let Some(branch) = BRANCH.captures(&content).and_then(|found| found.get(1)) else {
            continue;
        };
        let mut files = Vec::new();
        for line in content
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
        {
            if line.starts_with("## Cach go") {
                break;
            }
            if let Some(file) = line
                .strip_prefix("## ")
                .filter(|file| !file.is_empty() && *file != "Cach go")
            {
                files.push(file.to_owned());
            }
        }
        let at = iso_time(at_ms);
        let branch = branch.as_str().to_owned();
        if newest
            .get(&branch)
            .is_none_or(|previous| previous.block.at < at)
        {
            newest.insert(
                branch.clone(),
                Brief {
                    block: LedgerMergeBlock {
                        repo: repo.to_owned(),
                        branch,
                        at,
                        brief_path: brief_path.to_string_lossy().into_owned(),
                        files,
                    },
                    at_ms,
                },
            );
        }
    }
    let mut briefs: Vec<Brief> = newest.into_values().collect();
    briefs.sort_by(|a, b| locale_cmp(&a.block.branch, &b.block.branch));
    briefs
}

/// The brief names of a folder as (stamp, name), newest stamp first, at most `BRIEFS_MAX`.
fn newest_brief_names(entries: std::fs::ReadDir) -> Vec<(String, String)> {
    let mut names: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stamp = CONFLICT_FILE.captures(&name)?.get(1)?.as_str().to_owned();
            Some((stamp, name))
        })
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    names.truncate(BRIEFS_MAX);
    names
}

fn read_capped(file: &Path) -> Option<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(file)
        .ok()?
        .take(BRIEF_MAX_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// `YYYYMMDD-HHMMSS` read as local time.
fn local_stamp(stamp: &str) -> Option<i64> {
    let (date, time) = stamp.split_once('-')?;
    if date.len() != 8 || time.len() != 6 {
        return None;
    }
    let text = format!(
        "{}-{}-{} {}:{}:{}",
        &date[..4],
        &date[4..6],
        &date[6..],
        &time[..2],
        &time[2..4],
        &time[4..]
    );
    super::text::parse_time(Some(&text))
}

/// `path.resolve(base, relative)`: absolute, `.` and `..` folded, native separators.
fn resolve(base: &str, relative: &str) -> PathBuf {
    let joined = Path::new(base).join(relative);
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if cfg!(windows) {
        PathBuf::from(out.to_string_lossy().replace('/', "\\"))
    } else {
        out
    }
}

fn fallback_common_dir(repo: &str) -> Option<PathBuf> {
    let git_dir = resolve(repo, ".git");
    git_dir.is_dir().then_some(git_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brief_name_should_carry_its_stamp() {
        let found = CONFLICT_FILE
            .captures("conflict-feat-x-20261201-101500.md")
            .and_then(|c| c.get(1));
        assert_eq!(found.map(|m| m.as_str()), Some("20261201-101500"));
    }

    #[test]
    fn a_stamp_should_read_as_local_time() {
        assert!(local_stamp("20261201-101500").is_some());
    }

    #[test]
    fn resolve_should_fold_parent_segments() {
        let resolved = resolve("/a/b", "../c");
        assert!(resolved.ends_with("c") && !resolved.to_string_lossy().contains(".."));
    }

    fn brief_folder(name: &str) -> PathBuf {
        let common =
            std::env::temp_dir().join(format!("pa-merge-blocks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&common);
        std::fs::create_dir_all(common.join("merge-lane")).unwrap();
        common
    }

    fn write_brief(common: &Path, branch: &str, stamp: &str) {
        let file = common
            .join("merge-lane")
            .join(format!("conflict-{branch}-{stamp}.md"));
        std::fs::write(
            file,
            format!("# Xung dot khi rebase `{branch}` len main\n## a.ts\n"),
        )
        .unwrap();
    }

    fn branches(common: &Path) -> Vec<String> {
        let now_ms = local_stamp("20261219-120000").unwrap();
        let mut cache = MergeBlockCache::default();
        let blocks = cache.read("r", Some(common), now_ms);
        std::fs::remove_dir_all(common).unwrap();
        blocks.into_iter().map(|block| block.branch).collect()
    }

    #[test]
    fn other_files_should_not_count_against_the_brief_cap() {
        let common = brief_folder("junk");
        for index in 0..=BRIEFS_MAX {
            std::fs::write(
                common
                    .join("merge-lane")
                    .join(format!("a-note-{index:04}.txt")),
                "x",
            )
            .unwrap();
        }
        write_brief(&common, "feat", "20261219-110000");
        assert_eq!(branches(&common), vec!["feat".to_owned()]);
    }

    #[test]
    fn the_newest_briefs_should_be_read_when_a_folder_has_more_than_the_cap() {
        let common = brief_folder("newest");
        for index in 0..BRIEFS_MAX {
            write_brief(
                &common,
                "a",
                &format!("20261219-1{:02}{:02}", index / 60, index % 60),
            );
        }
        write_brief(&common, "b", "20261219-115959");
        assert!(branches(&common).contains(&"b".to_owned()));
    }

    #[test]
    fn a_repo_without_a_common_dir_should_have_no_blocks() {
        let mut cache = MergeBlockCache::default();
        assert_eq!(cache.read("r", None, 0), Vec::new());
    }
}
