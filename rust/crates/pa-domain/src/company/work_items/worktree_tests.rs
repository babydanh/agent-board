//! Ports `server/__tests__/squadWorktree.test.ts`, the pure parts. The tests drive the command
//! plans with a fake runner, as Node's recordingRunner does; `runCommand` (process spawning) is the
//! service's and is not ported.

use super::js::node_join;
use super::worktree::{
    CommandResult, CreateSquadWorktree, RemoveSquadWorktree, RemoveWorktreeOptions, SquadWorktree,
    SquadWorktreeOptions, Step, WorktreeRemoval, find_on_path, worktree_on_branch,
};

const FOLDER: &str = "/work/folder";
const REPO: &str = "/work/folder/app";
const GIT_WT: &str = "/usr/local/bin/git-wt";
const SHORT: &str = "1a2b3c4d";
const LIST: &str = "git worktree list --porcelain";

fn ok() -> CommandResult {
    result(0, "")
}

fn result(code: i32, stdout: &str) -> CommandResult {
    CommandResult {
        code,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

fn unexpected(line: &str) -> CommandResult {
    CommandResult {
        code: 1,
        stdout: String::new(),
        stderr: format!("unexpected command: {line}"),
    }
}

/// Runs a plan machine to its end with a fake runner; returns the outcome and each command line with its cwd.
fn drive<T>(
    mut step: impl FnMut(Option<&CommandResult>) -> Step<T>,
    mut answer: impl FnMut(&str) -> CommandResult,
) -> (T, Vec<(String, String)>) {
    let mut calls = Vec::new();
    let mut last: Option<CommandResult> = None;
    loop {
        match step(last.as_ref()) {
            Step::Run(plan) => {
                let line = std::iter::once(plan.file.clone())
                    .chain(plan.args.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                calls.push((line.clone(), plan.cwd.clone()));
                last = Some(answer(&line));
            }
            Step::Done(outcome) => return (outcome, calls),
        }
    }
}

fn options(folder_root: &str, git_wt: Option<&str>) -> SquadWorktreeOptions {
    SquadWorktreeOptions {
        repo: REPO.to_owned(),
        folder_root: folder_root.to_owned(),
        short_id: SHORT.to_owned(),
        git_wt: git_wt.map(str::to_owned),
    }
}

fn create(
    options: SquadWorktreeOptions,
    answer: impl FnMut(&str) -> CommandResult,
) -> (Result<SquadWorktree, String>, Vec<(String, String)>) {
    let mut machine = CreateSquadWorktree::new(options);
    drive(|last| machine.step(last), answer)
}

fn worktree(path: &str, branch: &str) -> SquadWorktree {
    SquadWorktree {
        path: path.to_owned(),
        branch: branch.to_owned(),
    }
}

fn lines(calls: &[(String, String)]) -> Vec<&str> {
    calls.iter().map(|(line, _)| line.as_str()).collect()
}

// squadWorktree.test.ts > createSquadWorktree > makes a git-wt worktree on a new squad branch and returns where git-wt put it
#[test]
fn create_makes_a_git_wt_worktree_and_returns_its_path() {
    let placed = format!("{FOLDER}/app.squad-{SHORT}");
    let mut listed = String::new();
    let (outcome, calls) = create(options(FOLDER, Some(GIT_WT)), |line| {
        if line == "git fetch origin" {
            return ok();
        }
        if line == LIST {
            return result(0, &listed);
        }
        if line.starts_with(&format!("{GIT_WT} switch")) {
            listed = format!("worktree {placed}\nHEAD 2\nbranch refs/heads/squad-{SHORT}\n\n");
            return ok();
        }
        unexpected(line)
    });
    assert_eq!(outcome, Ok(worktree(&placed, &format!("squad-{SHORT}"))));
    assert_eq!(
        lines(&calls),
        [
            "git fetch origin".to_owned(),
            LIST.to_owned(),
            format!("{GIT_WT} switch -c squad-{SHORT} --base origin/main --no-cd -y"),
            LIST.to_owned(),
        ]
    );
    assert!(calls.iter().all(|(_, cwd)| cwd == REPO));
}

// ... > makes a plain git worktree under the repo when git-wt is not installed
#[test]
fn create_makes_a_plain_git_worktree_without_git_wt() {
    let placed = node_join(&[REPO, ".worktrees", &format!("squad-{SHORT}")]);
    let add = format!("git worktree add -b squad/{SHORT} {placed} origin/main");
    let (outcome, calls) = create(options(FOLDER, None), |line| {
        if line == "git fetch origin" || line == LIST || line == add {
            return ok();
        }
        unexpected(line)
    });
    assert_eq!(outcome, Ok(worktree(&placed, &format!("squad/{SHORT}"))));
    assert_eq!(lines(&calls), ["git fetch origin", LIST, add.as_str()]);
}

// ... > reuses the worktree already on the squad branch instead of making another
#[test]
fn create_reuses_the_worktree_already_on_the_branch() {
    let existing = format!("{FOLDER}/app.squad-{SHORT}");
    let porcelain = format!(
        "worktree {REPO}\nHEAD 1\nbranch refs/heads/main\n\nworktree {existing}\nHEAD 2\nbranch refs/heads/squad-{SHORT}\n\n"
    );
    let (outcome, calls) = create(options(FOLDER, Some(GIT_WT)), |line| {
        if line == "git fetch origin" {
            return ok();
        }
        if line == LIST {
            return result(0, &porcelain);
        }
        unexpected(line)
    });
    assert_eq!(outcome, Ok(worktree(&existing, &format!("squad-{SHORT}"))));
    assert_eq!(lines(&calls), ["git fetch origin", LIST]);
}

// ... > stops when git fetch fails, before any worktree is listed or made
#[test]
fn create_stops_when_fetch_fails() {
    let (outcome, calls) = create(options(FOLDER, Some(GIT_WT)), |_| CommandResult {
        code: 128,
        stdout: String::new(),
        stderr: "fatal: unable to access remote\nmore detail".to_owned(),
    });
    assert_eq!(
        outcome,
        Err("git fetch origin lỗi: fatal: unable to access remote".to_owned())
    );
    assert_eq!(calls.len(), 1);
}

// ... > refuses a worktree that lands outside the folder
#[test]
fn create_refuses_a_worktree_outside_the_folder() {
    let outside = format!("/elsewhere/app.squad-{SHORT}");
    let porcelain = format!("worktree {outside}\nHEAD 2\nbranch refs/heads/squad-{SHORT}\n\n");
    let (outcome, _) = create(options(FOLDER, Some(GIT_WT)), |line| {
        if line == "git fetch origin" {
            return ok();
        }
        if line == LIST {
            return result(0, &porcelain);
        }
        unexpected(line)
    });
    assert_eq!(
        outcome,
        Err(format!("worktree nằm ngoài thư mục của đội ({outside})"))
    );
}

// ... > accepts the sibling `<folder>.worktrees` git-wt uses when the folder is the repo itself, and nothing beside it
#[test]
fn create_accepts_the_git_wt_sibling_only_when_the_folder_is_the_repo() {
    let placed_at = |folder_root: &str, placed: &str| {
        let porcelain = format!("worktree {placed}\nHEAD 2\nbranch refs/heads/squad-{SHORT}\n\n");
        create(options(folder_root, Some(GIT_WT)), move |line| {
            if line == "git fetch origin" {
                return ok();
            }
            if line == LIST {
                return result(0, &porcelain);
            }
            unexpected(line)
        })
        .0
    };
    let sibling = format!("{REPO}.worktrees/squad-{SHORT}");
    assert_eq!(
        placed_at(REPO, &sibling),
        Ok(worktree(&sibling, &format!("squad-{SHORT}")))
    );
    let lookalike = format!("{REPO}.worktrees-old/squad-{SHORT}");
    assert!(
        placed_at(REPO, &lookalike)
            .unwrap_err()
            .contains("worktree nằm ngoài thư mục của đội")
    );
    let folder_sibling = format!("{FOLDER}.worktrees/squad-{SHORT}");
    assert!(
        placed_at(FOLDER, &folder_sibling)
            .unwrap_err()
            .contains("worktree nằm ngoài thư mục của đội")
    );
}

// ... > fails when git-wt reports success but no worktree shows the squad branch
#[test]
fn create_fails_when_git_wt_leaves_no_worktree() {
    let (outcome, _) = create(options(FOLDER, Some(GIT_WT)), |line| {
        if line == "git fetch origin"
            || line == LIST
            || line.starts_with(&format!("{GIT_WT} switch"))
        {
            return ok();
        }
        unexpected(line)
    });
    assert_eq!(
        outcome,
        Err("git-wt chạy xong nhưng không thấy worktree của nhánh".to_owned())
    );
}

const REGISTRANT: &str = "linux/flutter/generated_plugins.cmake";

fn squad_worktree() -> SquadWorktree {
    worktree(
        &format!("{FOLDER}/app.squad-{SHORT}"),
        &format!("squad-{SHORT}"),
    )
}

fn remove(
    answer: impl FnMut(&str) -> CommandResult,
) -> (Result<WorktreeRemoval, String>, Vec<(String, String)>) {
    let mut machine = RemoveSquadWorktree::new(RemoveWorktreeOptions {
        repo: REPO.to_owned(),
        worktree: squad_worktree(),
        git_wt: None,
    });
    drive(|last| machine.step(last), answer)
}

// squadWorktree.test.ts > removeSquadWorktree > puts back files that differ only in line endings, then removes the worktree
#[test]
fn remove_restores_line_ending_rewrites_then_removes() {
    let restore = format!("git checkout -- {REGISTRANT}");
    let remove_line = format!("git worktree remove {}", squad_worktree().path);
    let mut restored = false;
    let (outcome, calls) = remove(|line| {
        if line == "git status --porcelain" {
            return result(
                0,
                &if restored {
                    String::new()
                } else {
                    format!(" M {REGISTRANT}\n")
                },
            );
        }
        if line == "git diff --ignore-cr-at-eol --quiet" {
            return ok();
        }
        if line == restore {
            restored = true;
            return ok();
        }
        if line.starts_with("git merge-base") || line == remove_line {
            return ok();
        }
        unexpected(line)
    });
    assert_eq!(outcome, Ok(WorktreeRemoval::Removed));
    assert!(lines(&calls).contains(&restore.as_str()));
}

// ... > keeps a worktree dirty when a change is more than line endings, touching nothing
#[test]
fn remove_keeps_a_real_change_dirty() {
    let restore = format!("git checkout -- {REGISTRANT}");
    let (outcome, calls) = remove(|line| {
        if line == "git status --porcelain" {
            return result(0, &format!(" M {REGISTRANT}\n"));
        }
        if line == "git diff --ignore-cr-at-eol --quiet" {
            return result(1, "");
        }
        unexpected(line)
    });
    assert_eq!(outcome, Ok(WorktreeRemoval::Dirty));
    assert!(!lines(&calls).contains(&restore.as_str()));
}

// ... > keeps a worktree with an untracked file dirty
#[test]
fn remove_keeps_an_untracked_file_dirty() {
    let (outcome, _) = remove(|line| {
        if line == "git status --porcelain" {
            return result(0, "?? notes.md\n");
        }
        unexpected(line)
    });
    assert_eq!(outcome, Ok(WorktreeRemoval::Dirty));
}

// ... > removes a clean worktree whose branch landed by squash: not an ancestor, but its content is in main
#[test]
fn remove_reads_a_squashed_branch_by_content() {
    let remove_line = format!("git worktree remove {}", squad_worktree().path);
    let run_for = |merged_tree: &str| {
        let merged = format!("{merged_tree}\n");
        let remove_line = remove_line.clone();
        remove(move |line| {
            if line == "git status --porcelain" {
                return ok();
            }
            if line.starts_with("git merge-base") {
                return result(1, "");
            }
            if line == "git rev-parse origin/main^{tree}" {
                return result(0, "tree-main\n");
            }
            if line.starts_with("git merge-tree --write-tree origin/main") {
                return result(0, &merged);
            }
            if line == remove_line {
                return ok();
            }
            unexpected(line)
        })
    };
    assert_eq!(run_for("tree-main").0, Ok(WorktreeRemoval::Removed));
    let (pending, calls) = run_for("tree-with-branch-changes");
    assert_eq!(pending, Ok(WorktreeRemoval::Unmerged));
    assert!(
        !lines(&calls)
            .iter()
            .any(|line| line.starts_with("git worktree remove"))
    );
}

// squadWorktree.test.ts > worktreeOnBranch > finds the path of the block with the branch checked out, across CRLF output
#[test]
fn worktree_on_branch_reads_crlf_porcelain() {
    let porcelain = [
        "worktree /work/folder/app",
        "HEAD 1",
        "branch refs/heads/main",
        "",
        &format!("worktree /work/folder/app.squad-{SHORT}"),
        "HEAD 2",
        &format!("branch refs/heads/squad-{SHORT}"),
        "",
        "worktree /work/folder/detached",
        "HEAD 3",
        "detached",
        "",
    ]
    .join("\r\n");
    assert_eq!(
        worktree_on_branch(&porcelain, &format!("squad-{SHORT}")),
        Some(format!("/work/folder/app.squad-{SHORT}"))
    );
    assert_eq!(worktree_on_branch(&porcelain, "squad-ffffffff"), None);
}

// squadWorktree.test.ts > findOnPath > returns the first PATH directory holding the program, skipping empty entries
#[test]
fn find_on_path_returns_the_first_directory_holding_the_program() {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let delimiter = if cfg!(windows) { ";" } else { ":" };
    let hit = node_join(&["/opt", "b", &format!("git-wt{suffix}")]);
    let path_value = [
        node_join(&["/opt", "a"]),
        String::new(),
        node_join(&["/opt", "b"]),
    ]
    .join(delimiter);
    assert_eq!(
        find_on_path("git-wt", Some(&path_value), |path| path == hit),
        Some(hit.clone())
    );
}

// ... > returns undefined when no PATH directory holds the program
#[test]
fn find_on_path_returns_none_without_a_hit() {
    assert_eq!(
        find_on_path("git-wt", Some(&node_join(&["/opt", "a"])), |_| false),
        None
    );
    assert_eq!(find_on_path("git-wt", Some(""), |_| true), None);
    assert_eq!(find_on_path("git-wt", None, |_| true), None);
}
