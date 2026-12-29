//! What a session elsewhere has to have before it starts: the commits only this computer holds that
//! its parts name or follow. They go along on the session's own branch when that only has to move
//! forward; two lines that went apart are said, never joined.

use std::collections::BTreeSet;
use std::path::Path;

use crate::orchestra::changes::git::run;

/// As long as git writes a commit, and as short as it is told apart.
const NAME_CHARS: std::ops::RangeInclusive<usize> = 7..=40;
/// The most commits one task is searched for.
const MAX_NAMED: usize = 8;
const SHORT: usize = 8;
const UNREAD: &str = "không đọc được commit của thợ, chưa gửi kèm được";
const HEADS: &str = "refs/heads/";
/// In every reason about two lines that went apart.
pub(super) const APART: &str = "rẽ nhau";

/// What one session is sent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Load {
    /// The commit its branch is pushed at.
    pub(super) tip: String,
    /// The commits of it that origin and the project's branch lack.
    pub(super) extra: BTreeSet<String>,
    /// Everything it is known to build on is in it.
    pub(super) whole: bool,
    /// A commit its task names that cannot go along, and why.
    pub(super) apart: Option<String>,
    /// The same of the part it follows, whose branch the machine merges itself.
    pub(super) beside: Option<String>,
}

/// Where the commits of a session come from.
#[derive(Debug, Default)]
pub(super) struct Wants {
    /// The commit its worker is at, when that has more than the project.
    pub(super) own: Option<String>,
    /// What its parts are told.
    pub(super) text: String,
    /// The branches a part says it stays here for.
    pub(super) branches: Vec<String>,
    /// The commits the workers it follows are at.
    pub(super) before: Vec<String>,
}

/// What git printed, when it printed anything.
async fn ask(dir: &Path, args: &[&str]) -> Option<String> {
    let out = run(dir, args).await.ok()?;
    let text = out.text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether `whole` holds `part`; `false` too when git cannot tell.
async fn holds(dir: &Path, whole: &str, part: &str) -> bool {
    let range = format!("{whole}..{part}");
    let missing = ask(dir, &["rev-list", "--count", &range]).await;
    missing.as_deref() == Some("0")
}

/// The words of `text` that could be a commit.
fn names(text: &str) -> Vec<&str> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let mut found: Vec<&str> = Vec::new();
    for word in words {
        let hex = word.chars().all(|c| c.is_ascii_hexdigit());
        if hex && NAME_CHARS.contains(&word.len()) && !found.contains(&word) {
            found.push(word);
        }
    }
    found
}

fn short(commit: &str) -> &str {
    commit.get(..SHORT).unwrap_or(commit)
}

/// Every word a reason about nothing but a missing base is made of. Any other word may be another
/// need of this computer.
const BASE_WORDS: &str = "code mã nền commit nhánh bản gốc chỉ mới đang còn có nằm ở trên máy này nhà \
                          đây chưa được đẩy push lên origin github remote của thợ phần trước khác \
                          cần là vì do và kho";

/// The words of a reason, a branch's name whole.
fn words(why: &str) -> impl Iterator<Item = &str> {
    let words = why.split(|c: char| !c.is_alphanumeric() && !"/-_.".contains(c));
    let words = words.map(|word| word.trim_matches(['.', '-']));
    words.filter(|word| !word.is_empty())
}

/// The branches a reason names: only a name with a folder is told from a word.
pub(super) fn branches(why: &str) -> Vec<String> {
    let named = words(why).filter(|word| word.contains('/'));
    named.map(str::to_owned).collect()
}

/// What a task calls a branch: any other name with a folder may be a file.
pub(super) fn branches_told(task: &str) -> Vec<String> {
    let all: Vec<&str> = words(task).collect();
    let told = all.windows(2).filter(|pair| {
        let called = pair[0].to_lowercase();
        ["nhánh", "branch"].contains(&called.as_str())
    });
    told.map(|pair| pair[1].to_owned()).collect()
}

/// Whether a part stays on this computer only for commits that are not on origin.
pub(super) fn only_for_base(why: &str) -> bool {
    let lower = why.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let known = |word: &str| {
        BASE_WORDS.split_whitespace().any(|one| one == word)
            || word.contains('/')
            || !names(word).is_empty()
    };
    has(&["nền", "commit", "nhánh"])
        && has(&["chỉ có", "chỉ nằm", "chưa đẩy", "chưa được đẩy", "chưa push"])
        // What is not committed cannot be sent.
        && !has(&["chưa commit", "chưa được commit", "chưa có commit"])
        && words(&lower).all(known)
}

/// Whether `commit` has commits that origin lacks; `None` when git cannot tell.
async fn unsent(dir: &Path, commit: &str) -> Option<bool> {
    let args = ["rev-list", "--count", commit, "--not", "--remotes=origin"];
    Some(ask(dir, &args).await? != "0")
}

/// What a session of the project in `dir`, now at `head`, is sent.
pub(super) async fn load(dir: &Path, head: &str, wants: &Wants) -> Load {
    let mut load = Load {
        tip: wants.own.clone().unwrap_or_else(|| head.to_owned()),
        ..Load::default()
    };
    // Something only this computer has goes along, and nothing that was named is unknown.
    let (mut carried, mut unknown) = (!wants.before.is_empty(), false);
    let named = names(&wants.text);
    unknown |= named.len() > MAX_NAMED;
    let named = named.into_iter().take(MAX_NAMED).map(str::to_owned);
    let branches = wants.branches.iter();
    let branches = branches.map(|branch| format!("{HEADS}{branch}"));
    for name in named.chain(branches) {
        let commit = format!("{name}^{{commit}}");
        let Some(base) = ask(dir, &["rev-parse", "--verify", "--quiet", &commit]).await else {
            // A number may be a date or a size, and "nhánh này" names no branch.
            let word = name
                .strip_prefix(HEADS)
                .is_some_and(|one| !one.contains('/'));
            unknown |= !word && !name.chars().all(|c| c.is_ascii_digit());
            continue;
        };
        // A machine fetches what origin has.
        if unsent(dir, &base).await == Some(false) {
            continue;
        }
        match load.take(dir, &base).await {
            Ok(()) => carried = true,
            Err(why) => load.apart = Some(why),
        }
    }
    for base in &wants.before {
        if let Err(why) = load.take(dir, base).await {
            load.beside = Some(why);
        }
    }
    load.whole = carried && !unknown && load.apart.is_none() && load.beside.is_none();
    if load.tip != head {
        match beyond(dir, &load.tip, &[head]).await {
            Some(extra) => load.extra = extra,
            // What cannot be counted cannot be shown, so it is not sent.
            None => {
                load = Load {
                    tip: head.to_owned(),
                    apart: Some(UNREAD.to_owned()),
                    ..Load::default()
                }
            }
        }
    }
    load
}

/// The commits of `tip` that neither origin nor what is `known` has; `None` when git cannot tell.
pub(super) async fn beyond(dir: &Path, tip: &str, known: &[&str]) -> Option<BTreeSet<String>> {
    let args = [&["rev-list", tip, "--not", "--remotes=origin"], known].concat();
    let listed = run(dir, &args).await.ok().filter(|out| !out.cut)?;
    Some(listed.text.lines().map(str::to_owned).collect())
}

impl Load {
    /// `reason` for the card, with what could not go along.
    pub(super) fn noted(&self, reason: &str) -> String {
        let notes = self.apart.iter().chain(&self.beside);
        notes.fold(reason.to_owned(), |said, note| format!("{said} · {note}"))
    }

    /// Moves forward to `base`, or says that the two went apart.
    async fn take(&mut self, dir: &Path, base: &str) -> Result<(), String> {
        if holds(dir, &self.tip, base).await {
            return Ok(());
        }
        if holds(dir, base, &self.tip).await {
            base.clone_into(&mut self.tip);
            return Ok(());
        }
        let (ours, theirs) = (short(&self.tip), short(base));
        Err(format!(
            "commit nền {theirs} và nhánh sẽ gửi ({ours}) {APART}, app không tự gộp"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{names, only_for_base};

    #[test]
    fn a_task_names_commits_by_what_git_would_write() {
        let text = "Từ e0b0ae86 (nhánh orchestra/o19), xem `41f4a6e468f7d69cb8bf35ef0d87e1b2b313a296`, \
                    e0b0ae86; không phải abc12, cổng 3000 hay facadexyz.";
        let all = ["e0b0ae86", "41f4a6e468f7d69cb8bf35ef0d87e1b2b313a296"];
        assert_eq!(names(text), all);
    }

    #[test]
    fn only_a_reason_about_a_missing_base_can_be_lifted() {
        for why in ["Code nền chỉ có trên máy này", "Commit chưa đẩy lên"] {
            assert!(only_for_base(why), "{why}");
        }
        for why in [
            "",
            "Cần khoá VNPay",
            "Thay đổi chưa commit chỉ có ở đây",
            "Dữ liệu nền chỉ có trên máy này",
            "Cần Roblox Studio, nhánh chưa push",
            "Thay đổi chưa được commit, chỉ có trên máy này",
            "Nền chưa được commit, chỉ có trên máy này",
        ] {
            assert!(!only_for_base(why), "{why}");
        }
    }
}
