//! New work while a worker is busy: it runs beside, in a worktree of its own, only when it surely
//! touches nothing the busy one does. In doubt it waits its turn.

use std::path::Path;

use super::{State, free_look, next_id, now_ms};
use crate::conductor::{Conductor, Worktree};
use crate::wire::PlanPart;

/// Workers that may work at the same time, over all projects.
const MAX_AT_ONCE: usize = 5;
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

/// Whether two pieces of work may trip each other. Files not named are doubt.
fn clash(one: &[String], other: &[String]) -> bool {
    if one.is_empty() || other.is_empty() {
        return true;
    }
    let other: Vec<String> = other.iter().map(|f| plain(f)).collect();
    one.iter().map(|f| plain(f)).any(|a| {
        let meets = |b: &String| {
            a == *b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
        };
        shared(&a) || other.iter().any(|b| shared(b) || meets(b))
    })
}

/// The second worker `part` goes to while `first` is busy; `None` leaves it queued on `first`.
/// `given` is what the same press already gave `first`.
pub(super) fn beside(
    state: &mut State,
    project: &str,
    first: &str,
    part: &PlanPart,
    given: Option<&[String]>,
) -> Option<String> {
    // What waits for another part cannot run beside it.
    if !part.after.is_empty() {
        return None;
    }
    let busy = state.find(first)?.work_files();
    let busy = match (busy, given) {
        (None, None) => return None,
        (busy, given) => {
            let both = [busy, given.map(<[String]>::to_vec)];
            let lists: Vec<Vec<String>> = both.into_iter().flatten().collect();
            // One list that names nothing makes the whole unknown.
            let unknown = lists.iter().any(Vec::is_empty);
            if unknown { Vec::new() } else { lists.concat() }
        }
    };
    if clash(&busy, &part.files) {
        return None;
    }
    let name = format!("{} 2", part.to);
    let crew = |c: &&Conductor| c.parent() == Some(project);
    let second = state.conductors.iter().filter(crew);
    let mut second = second.filter(|c| c.name().eq_ignore_ascii_case(&name));
    if let Some(second) = second.next() {
        // With commits of its own still unmerged, more work on top would be on old code.
        let unmerged = second.worktree().is_some_and(crate::git::unmerged);
        let free = second.work_files().is_none() && !unmerged;
        return free.then(|| second.id().to_owned());
    }
    let working = state.conductors.iter().filter(|c| c.is_worker());
    if working.filter(|c| c.work_files().is_some()).count() >= MAX_AT_ONCE {
        return None;
    }
    hire_beside(state, project, first, &name)
}

/// The folder and branch of worker `id`'s own copy of `repository`, made when it first starts.
pub(super) fn own_tree(id: &str, repository: &str) -> (String, Worktree) {
    let folder = Path::new(repository).join(format!(".claude/worktrees/orchestra-{id}"));
    let tree = Worktree {
        repository: repository.to_owned(),
        branch: format!("orchestra/{id}-{}", now_ms()),
        forked: String::new(),
    };
    (folder.to_string_lossy().into_owned(), tree)
}

fn hire_beside(state: &mut State, project: &str, first: &str, name: &str) -> Option<String> {
    let (repository, account) = state.find(first).map(|c| {
        // The first one may itself work in a copy.
        let own = c.worktree().map(|tree| tree.repository.clone());
        let repository = own.unwrap_or_else(|| c.folder().to_owned());
        (repository, c.account().cloned())
    })?;
    let id = next_id(state);
    // Without a repository it could only write over the first one's files.
    let forked = crate::git::head(Path::new(&repository))?;
    let (folder, mut tree) = own_tree(&id, &repository);
    tree.forked = forked;
    let look = free_look(state);
    let mut worker = Conductor::new(&id, name, &folder, look);
    worker.make_worker(project);
    worker.set_worktree(tree);
    // Cannot be refused: it has not started.
    let _ = worker.choose_account(account);
    state.conductors.push(worker);
    Some(id)
}

/// The second workers of `project` that have nothing to do and whose last work ended well, each
/// with its worktree and folder.
pub(super) fn idle_seconds(state: &State, project: &str) -> Vec<(String, Worktree, String)> {
    let crew = state.conductors.iter();
    let crew = crew.filter(|c| c.parent() == Some(project) && c.work_files().is_none());
    let crew = crew.filter(|c| !c.failed() && !c.has_on_desk() && !awaited(state, c.id()));
    let seconds = crew.filter_map(|c| Some((c, c.worktree()?)));
    let seconds = seconds.filter(|(_, tree)| !tree.forked.is_empty());
    seconds
        .map(|(c, tree)| (c.id().to_owned(), tree.clone(), c.folder().to_owned()))
        .collect()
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
