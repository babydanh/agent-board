//! Workspace path resolution (`resolveWorkspaceTarget`) and the lexical half of Node's
//! `path.resolve`.

use std::path::{Component, Path, PathBuf};

use crate::company::store::FileStore;

/// Node's `path.resolve` without the process cwd: `.` and `..` folded, separators normalized.
/// An absolute `rel` replaces `base`; a relative result keeps its leading `..`.
pub(crate) fn lexical_resolve(base: Option<&Path>, rel: &Path) -> PathBuf {
    let joined = match base {
        Some(base) if !rel.is_absolute() => base.join(rel),
        _ => rel.to_path_buf(),
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            Component::Normal(name) => out.push(name),
        }
    }
    out
}

/// What Node's `path.relative(root, target)` yields when `target` is under `root`; `None` when
/// it is not, or when the relative text starts with two dots (Node's `startsWith('..')` test also
/// catches a name like `..foo`, and this port keeps that).
fn relative_inside<'a>(root: &Path, target: &'a Path) -> Option<&'a Path> {
    let relative = target.strip_prefix(root).ok()?;
    match relative.components().next() {
        Some(component) if component.as_os_str().to_string_lossy().starts_with("..") => None,
        _ => Some(relative),
    }
}

/// A target resolved inside the workspace: the canonical root, the target under it as the
/// caller spelled it (lexical), and the target's real path (links of its existing part
/// followed).
pub(crate) struct ResolvedTarget {
    pub(crate) real_root: PathBuf,
    pub(crate) lexical: PathBuf,
    pub(crate) real: PathBuf,
}

/// Core of [`resolve_workspace_target`]. The walk to the nearest existing ancestor probes with
/// `lstat` (no link followed), so a link is canonicalized itself: a dangling link, or one to a
/// FIFO or device outside, cannot be judged by its parent directory; a link that does not
/// resolve gives `None`.
pub(crate) fn resolve_inside(
    fs: &impl FileStore,
    workspace_root: &Path,
    relative_path: &str,
) -> Option<ResolvedTarget> {
    if !workspace_root.is_absolute() {
        return None;
    }
    let root = lexical_resolve(None, workspace_root);
    let target = lexical_resolve(Some(&root), Path::new(relative_path));
    let relative = relative_inside(&root, &target)?;

    let mut existing = target.as_path();
    while existing != root && !fs.exists_no_follow(existing) {
        match existing.parent() {
            Some(parent) => existing = parent,
            None => break,
        }
    }
    let real_root = fs.canonicalize(&root).ok()?;
    let real_existing = fs.canonicalize(existing).ok()?;
    relative_inside(&real_root, &real_existing)?;
    let missing_tail = target.strip_prefix(existing).ok()?;
    Some(ResolvedTarget {
        lexical: real_root.join(relative),
        real: real_existing.join(missing_tail),
        real_root,
    })
}

/// Canonical path of a workspace-relative target, tolerating a file that does not exist yet by
/// canonicalizing the nearest existing ancestor. `None` for anything whose real path leaves the
/// workspace, including through a symlink or a Windows junction, and for a link that does not
/// resolve (dangling).
///
/// Decision: `workspace_root` must be absolute (Node would resolve a relative one against its
/// process cwd, which this crate does not have); a relative root gives `None`, which the policy
/// turns into a refusal. Containment is checked case-sensitively; the host passes the canonical
/// root, so a path spelled in another case is refused (fail closed) instead of accepted. Node
/// probes with `fs.existsSync` (follows links), so it still judges a dangling link by its
/// parent; parity for Node is left to a later task.
#[must_use]
pub fn resolve_workspace_target(
    fs: &impl FileStore,
    workspace_root: &Path,
    relative_path: &str,
) -> Option<PathBuf> {
    resolve_inside(fs, workspace_root, relative_path).map(|resolved| resolved.lexical)
}
