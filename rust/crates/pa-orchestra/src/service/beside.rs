//! Who takes new work: the worker it names, else a free one of the same name family, else one more.
//! Beside a busy worker it runs only when it surely touches nothing that one does; in doubt it waits
//! its turn. Each writes in a folder of its own.

use std::collections::HashMap;
use std::path::Path;

use super::{State, free_look, next_id, now_ms};
use crate::conductor::{Conductor, Worktree, family};
use crate::wire::PlanPart;

/// Files that two pieces of work cannot both change without trouble at the merge.
const LOCKFILES: [&str; 6] = [
    "cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "pubspec.lock",
];
/// Parts of a path that say it is shared: tables, their changes and the texts.
const SHARED: [&str; 6] = ["migration", "schema", "i18n", "l10n", "locales/", ".arb"];

fn plain(file: &str) -> String {
    let file = file.trim().replace('\\', "/").to_lowercase();
    file.trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned()
}

fn shared(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    LOCKFILES.contains(&name) || SHARED.iter().any(|part| file.contains(part))
}

/// Whether a file of the one is, or is in or above, one of the other.
fn meet(one: &[String], other: &[String]) -> bool {
    let other: Vec<String> = other.iter().map(|f| plain(f)).collect();
    one.iter().map(|f| plain(f)).any(|a| {
        let mut other = other.iter();
        other.any(|b| a == *b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/")))
    })
}

/// Whether two pieces of work may trip each other. Files not named are doubt.
fn clash(one: &[String], other: &[String]) -> bool {
    let mut both = one.iter().chain(other);
    let shares = both.any(|file| shared(&plain(file)));
    one.is_empty() || other.is_empty() || shares || meet(one, other)
}

/// What a worker's own copy is of, else its folder.
fn repository_of(worker: &Conductor) -> &str {
    let tree = worker.worktree();
    tree.map_or(worker.folder(), |tree| &tree.repository)
}

fn holds_work(worker: &Conductor) -> bool {
    let tree = worker.worktree();
    tree.is_some_and(|tree| crate::git::holds_work(tree, Path::new(worker.folder())))
}

/// Whether other work can go to this one now: nothing to do, nothing that waits for it or for the
/// user, nothing of its own that is not merged, and nobody else at work in its folder.
fn is_free(state: &State, one: &Conductor) -> bool {
    let at_work = |c: &Conductor| c.work_files().is_some() || awaited(state, c.id());
    let mut others = state.conductors.iter().filter(|c| c.id() != one.id());
    let away = |c: &Conductor| !c.away_jobs(one.id()).is_empty();
    !at_work(one)
        && !one.has_on_desk()
        && !others.clone().any(away)
        && !others.any(|c| c.is_worker() && c.folder() == one.folder() && at_work(c))
        && !holds_work(one)
}

/// The free worker of the family of `name` with the lowest number, in `repository`. `given` are
/// those that got something in this press.
pub(super) fn free_one(
    state: &State,
    project: &str,
    repository: &str,
    name: &str,
    given: &HashMap<String, Vec<String>>,
) -> Option<String> {
    let base = family(name).to_lowercase();
    let crew = state.conductors.iter().filter(|c| {
        let named = c.name().to_lowercase();
        c.parent() == Some(project) && family(&named) == base
    });
    let mut crew: Vec<&Conductor> = crew
        .filter(|c| !given.contains_key(c.id()) && repository_of(c) == repository)
        .collect();
    crew.sort_by_key(|c| number(c.name()));
    // Runs git last, and only until one is found.
    let found = crew.into_iter().find(|c| is_free(state, c));
    found.map(|c| c.id().to_owned())
}

fn number(name: &str) -> u32 {
    let number = name[family(name).len()..].trim().parse();
    number.unwrap_or(1)
}

/// Who takes `part` instead of `first`, the worker it names; `None` leaves it to `first`, queued
/// there when that one is busy. `given` is what this press gave each so far.
pub(super) fn beside(
    state: &mut State,
    project: &str,
    first: &str,
    part: &PlanPart,
    given: &HashMap<String, Vec<String>>,
) -> Option<String> {
    let follows = state.find(project)?.goes_on_from(&part.job_id);
    let one = state.conductors.iter().find(|c| c.id() == first)?;
    let held = [one.work_files(), given.get(first).cloned()];
    let held: Vec<Vec<String>> = held.into_iter().flatten().collect();
    if held.is_empty() {
        // It goes on from what it holds, or on the same files: there it belongs.
        let same = one.was_on(&follows) || meet(one.last_files(), &part.files);
        if same || !holds_work(one) {
            return None;
        }
    }
    // Who does the part before it, when that one had to go to another of the family.
    if let Some(before) = before_in_family(state, project, first, part) {
        return Some(before);
    }
    if !held.is_empty() {
        // What waits for another part cannot run beside it.
        if !part.after.is_empty() {
            return None;
        }
        // One list that names nothing makes the whole unknown.
        let unknown = held.iter().any(Vec::is_empty);
        let busy = if unknown { Vec::new() } else { held.concat() };
        if clash(&busy, &part.files) {
            return None;
        }
    }
    let one = state.conductors.iter().find(|c| c.id() == first)?;
    let repository = repository_of(one).to_owned();
    let free = free_one(state, project, &repository, &part.to, given);
    free.or_else(|| hire_beside(state, project, first, &part.to))
}

fn before_in_family(state: &State, project: &str, first: &str, part: &PlanPart) -> Option<String> {
    let find = |id: &str| state.conductors.iter().find(|c| c.id() == id);
    let base = family(&part.to).to_lowercase();
    let before = find(project)?.workers_before(&part.job_id);
    let same = |id: &String| {
        *id != first && find(id).is_some_and(|c| family(&c.name().to_lowercase()) == base)
    };
    before.into_iter().find(same)
}

/// The folder and branch of worker `id`'s own copy of `repository`, made when it first starts.
pub(super) fn own_tree(id: &str, repository: &str) -> (String, Worktree) {
    let folder = Path::new(repository).join(format!(".claude/worktrees/orchestra-{id}"));
    let tree = Worktree {
        repository: repository.to_owned(),
        branch: format!("orchestra/{id}-{}", now_ms()),
    };
    (folder.to_string_lossy().into_owned(), tree)
}

/// One more of the family of `name`, in a copy of its own of what `first` works on.
fn hire_beside(state: &mut State, project: &str, first: &str, name: &str) -> Option<String> {
    let taken = |name: &str| {
        let mut crew = state.conductors.iter();
        crew.any(|c| c.parent() == Some(project) && c.name().to_lowercase() == name.to_lowercase())
    };
    let base = family(name);
    let name = (2..=u32::MAX).map(|n| format!("{base} {n}"));
    let name = name.into_iter().find(|name| !taken(name))?;
    let (repository, account) = state.find(first).map(|c| {
        // The first one may itself work in a copy.
        let own = c.worktree().map(|tree| tree.repository.clone());
        let repository = own.unwrap_or_else(|| c.folder().to_owned());
        (repository, c.account().cloned())
    })?;
    let id = next_id(state);
    // Without a repository it could only write over the first one's files.
    crate::git::head(Path::new(&repository))?;
    let (folder, tree) = own_tree(&id, &repository);
    let look = free_look(state);
    let mut worker = Conductor::new(&id, &name, &folder, look);
    worker.make_worker(project);
    worker.set_worktree(tree);
    // Cannot be refused: it has not started.
    let _ = worker.choose_account(account);
    state.conductors.push(worker);
    Some(id)
}

/// Whether a part given to `id` is not over, waiting for another one included.
pub(super) fn awaited(state: &State, id: &str) -> bool {
    let mut all = state.conductors.iter();
    all.any(|c| !c.open_jobs_to(id).is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[&str]) -> Vec<String> {
        list.iter().map(|f| (*f).to_owned()).collect()
    }

    #[test]
    fn only_work_that_surely_touches_something_else_runs_beside() {
        let running = files(&["src/roster/", "web/a.ts"]);
        for waits in [
            &[][..],
            &["src/roster/team.ts"],
            &["./web/A.ts"],
            &["src\\roster"],
            &["pnpm-lock.yaml"],
            &["db/migrations/1.sql"],
            &["app/l10n/vi.arb"],
        ] {
            assert!(clash(&running, &files(waits)), "{waits:?}");
        }
        assert!(!clash(&running, &files(&["src/match.ts", "web/b.ts"])));
    }
}
