//! What a worker is for, as its past parts tell: the label the project and the user choose it by.

use serde::{Deserialize, Serialize};

use super::{Conductor, assign::Work, memory};
use crate::job::clip;

/// Parts remembered of a worker.
const MAX_PAST: usize = 8;
/// Characters of the label, and of the folder in it.
const MAX_LABEL: usize = 80;
const MAX_AREA: usize = 30;
/// Bytes of the title of its last part, where the project reads it.
const MAX_TITLE: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Past {
    title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<String>,
}

/// What a worker did so far.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Known {
    /// Newest last.
    past: Vec<Past>,
    /// The jobs its session was last on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    last: Vec<String>,
}

/// One line, without what looks like a secret: hidden before anything is cut, which could leave
/// half a key that no pattern knows.
fn plain(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    memory::filtered(&words.join(" "))
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let start: String = text.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", start.trim_end())
}

/// The last two folders above a file.
fn area(file: &str) -> Option<String> {
    let file = file.replace('\\', "/");
    let (folder, _) = file.trim_end_matches('/').rsplit_once('/')?;
    let names: Vec<&str> = folder
        .split('/')
        .filter(|n| !matches!(*n, "" | "."))
        .collect();
    let last = &names[names.len().saturating_sub(2)..];
    (!last.is_empty()).then(|| last.join("/"))
}

impl Known {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn add(&mut self, title: &str, files: &[String]) {
        let title = plain(title);
        // Done again it is no other thing it knows; the newest stands last.
        self.past.retain(|one| one.title != title);
        let files = files.to_vec();
        self.past.push(Past { title, files });
        let excess = self.past.len().saturating_sub(MAX_PAST);
        self.past.drain(..excess);
    }

    /// The folder most of its files are in; of two, the one it was in last.
    fn area(&self) -> Option<String> {
        let files = self.past.iter().flat_map(|one| &one.files);
        let all: Vec<String> = files.filter_map(|file| area(file)).collect();
        let most = all
            .iter()
            .max_by_key(|one| all.iter().filter(|other| other == one).count())?;
        let shown = plain(most);
        (shown.chars().count() <= MAX_AREA).then_some(shown)
    }

    fn label(&self) -> Option<String> {
        let area = self
            .area()
            .map_or_else(String::new, |area| format!(" · {area}"));
        let room = MAX_LABEL - area.chars().count();
        let mut titles = self.past.iter().rev().map(|one| one.title.as_str());
        let mut label = cut(titles.next()?, room);
        for title in titles {
            if label.chars().count() + 2 + title.chars().count() <= room {
                label = format!("{label}, {title}");
            }
        }
        Some(label + &area)
    }
}

impl Conductor {
    /// What this worker is for, at most 80 characters.
    #[must_use]
    pub fn knows(&self) -> Option<String> {
        self.known.label().filter(|_| self.is_worker())
    }

    /// The title of the last part it was given.
    pub(crate) fn last_part(&self) -> Option<String> {
        Some(clip(&self.known.past.last()?.title, MAX_TITLE))
    }

    /// The files of the last part it was given.
    pub(crate) fn last_files(&self) -> &[String] {
        self.known.past.last().map_or(&[], |one| &one.files)
    }

    /// It has a part on another machine: its session here knows nothing of it.
    pub(crate) fn learns(&mut self, title: &str, files: &[String]) {
        self.known.add(title, files);
        self.changed();
    }

    /// It begins on `work` in its session here.
    pub(super) fn begins(&mut self, work: &Work) {
        self.known.last = vec![work.job.clone()];
        self.known.add(&work.title, &work.files);
    }

    /// `work` is taken into what it does.
    pub(super) fn takes_in(&mut self, work: &Work) {
        self.known.last.push(work.job.clone());
        self.known.add(&work.title, &work.files);
    }

    /// Files its last part changed, when none were named before.
    pub(super) fn touched(&mut self, files: Vec<String>) {
        if let Some(last) = self
            .known
            .past
            .last_mut()
            .filter(|one| one.files.is_empty())
        {
            last.files = files;
        }
    }

    /// Whether one of these jobs is what its session was last on.
    pub(crate) fn was_on(&self, jobs: &[String]) -> bool {
        self.known.last.iter().any(|job| jobs.contains(job))
    }

    /// The jobs `job` comes after or stands in for, however many steps back.
    pub(crate) fn goes_on_from(&self, job: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut next = vec![job.to_owned()];
        while let Some(id) = next.pop() {
            let after = self.jobs.iter().filter(|one| one.wire.id == id);
            let after = after.flat_map(|one| &one.wire.after);
            let instead = self.doubles.instead.iter().filter(|(new, _)| *new == id);
            for before in after.chain(instead.flat_map(|(_, old)| old)) {
                if !found.contains(before) {
                    found.push(before.clone());
                    next.push(before.clone());
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(past: &[(&str, &[&str])]) -> Known {
        let mut known = Known::default();
        for (title, files) in past {
            let files: Vec<String> = files.iter().map(|f| (*f).to_owned()).collect();
            known.add(title, &files);
        }
        known
    }

    /// TC-REUSE-03
    #[test]
    fn the_label_says_the_newest_parts_and_where_most_files_are() {
        let one = known(&[
            ("Quyền tệp", &["web/src/deal/a.ts", "web/src/deal/b.ts"]),
            ("Hợp đồng", &["README.md", "web/x.ts"]),
        ]);
        assert_eq!(one.label().unwrap(), "Hợp đồng, Quyền tệp · src/deal");
        assert_eq!(known(&[]).label(), None);
        let long = known(&[(&"dài ".repeat(60), &["a/b.ts"]), (&"ơ ".repeat(70), &[])]);
        let label = long.label().unwrap();
        assert!(
            label.chars().count() <= 80 && label.ends_with("… · a"),
            "{label}"
        );
    }

    /// TC-REUSE-03: a key at the cut is not left half to see.
    #[test]
    fn no_secret_is_in_the_label() {
        let key = format!("ghp_{}", "c3".repeat(15));
        let one = known(&[(
            &format!("{} {key}", "x".repeat(60)),
            &[&format!("{key}/a.ts")],
        )]);
        let label = one.label().unwrap();
        assert!(!label.contains("ghp_"), "{label}");
    }
}
