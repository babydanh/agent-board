//! What is checked out where a project is, read from the files of git itself: the state machine
//! needs it for two decisions and no program may run for them.

use std::fs;
use std::path::Path;

/// The top folder of the repository `folder` is in, with forward slashes, and the branch checked
/// out there (`None` when detached or unreadable). `None` outside a repository.
#[must_use]
pub fn repository(folder: &Path) -> Option<(String, Option<String>)> {
    let root = folder.ancestors().find(|dir| dir.join(".git").exists())?;
    Some((root.to_str()?.replace('\\', "/"), branch(root)))
}

fn branch(root: &Path) -> Option<String> {
    let dot = root.join(".git");
    // In a linked worktree `.git` is a file that names the folder.
    let git = if dot.is_dir() {
        dot
    } else {
        let link = fs::read_to_string(dot).ok()?;
        root.join(link.strip_prefix("gitdir:")?.trim())
    };
    let head = fs::read_to_string(git.join("HEAD")).ok()?;
    // `.invalid`: what HEAD says in a reftable repository, whose branch is kept elsewhere.
    let name = head.strip_prefix("ref: refs/heads/")?.trim();
    let name = (name != ".invalid").then_some(name)?;
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_branch_is_read_from_a_repository_and_from_a_worktree_of_it() {
        let root = std::env::temp_dir().join(format!(
            "pa-orchestra-git-{}",
            pa_os::system::random_uuid().unwrap_or_default()
        ));
        let linked = root.join("linked");
        fs::create_dir_all(root.join(".git").join("worktrees").join("w")).unwrap_or_default();
        fs::create_dir_all(root.join("sub")).unwrap_or_default();
        fs::create_dir_all(&linked).unwrap_or_default();
        let write = |path: &Path, text: &str| assert!(fs::write(path, text).is_ok());
        write(&root.join(".git").join("HEAD"), "ref: refs/heads/feat/x\n");
        write(
            &root.join(".git").join("worktrees").join("w").join("HEAD"),
            "0123456789012345678901234567890123456789\n",
        );
        write(&linked.join(".git"), "gitdir: ../.git/worktrees/w\n");

        let text = root.to_str().unwrap_or_default().replace('\\', "/");
        let on = |branch: &str| Some((text.clone(), Some(branch.to_owned())));
        assert_eq!(repository(&root.join("sub")), on("feat/x"));
        assert_eq!(repository(&linked).map(|(_, branch)| branch), Some(None));
        assert!(fs::remove_dir_all(&root).is_ok());
    }

    #[test]
    fn a_reftable_repository_does_not_tell_its_branch_here() {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-orchestra-reftable-{id}"));
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/.invalid\n").unwrap();
        assert_eq!(repository(&root).unwrap().1, None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
