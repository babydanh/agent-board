//! The `node:path` and `fs.realpath` operations the Node projects code uses
//! (`path.resolve`, `toPathKey`, `path.relative` containment), with this
//! platform's rules, so keys and ids come out spelled as Node spells them.

use std::io;

use crate::herdr::node_path::{self, Style};

const STYLE: Style = Style::NATIVE;

/// `path.resolve(path)`: absolute against the process directory, normalized.
pub(crate) fn resolve(path: &str) -> String {
    node_path::resolve(STYLE, ".", path)
}

/// `path.resolve(base, path)`.
pub(crate) fn resolve_from(base: &str, path: &str) -> String {
    node_path::resolve(STYLE, base, path)
}

/// Case folding of a resolved path where the file system ignores case (win32).
fn fold(path: String) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path
    }
}

/// `toPathKey`: the resolved path, lower case on Windows; an empty path stays empty.
pub(crate) fn to_path_key(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    fold(resolve(path))
}

/// `canonicalKey` of the tree and the store: `path.resolve`, then
/// `toLocaleLowerCase('en-US')` on Windows.
pub(crate) fn canonical_key(path: &str) -> String {
    fold(resolve(path))
}

/// `pathContains`: `candidate` is `parent` or inside it (`path.relative` neither
/// leaves it nor is absolute).
pub(crate) fn path_contains(parent: &str, candidate: &str) -> bool {
    let parent = fold(resolve(parent));
    let candidate = fold(resolve(candidate));
    if parent == candidate {
        return true;
    }
    let separator = if cfg!(windows) { '\\' } else { '/' };
    if parent.ends_with(separator) {
        candidate.starts_with(&parent)
    } else {
        candidate
            .strip_prefix(&parent)
            .is_some_and(|rest| rest.starts_with(separator))
    }
}

/// `path.basename`.
pub(crate) fn basename(path: &str) -> &str {
    node_path::basename(STYLE, path)
}

/// `path.dirname` of a resolved path.
pub(crate) fn dirname(path: &str) -> String {
    node_path::dirname(STYLE, path)
}

/// `path.isAbsolute`.
pub(crate) fn is_absolute(path: &str) -> bool {
    node_path::is_absolute(STYLE, path)
}

/// `path.join(base, name)` for a file to open (its spelling never leaves the process).
pub(crate) fn join(base: &str, name: &str) -> String {
    node_path::join(STYLE, &[base, name])
}

/// `fs.realpath`: the real path as Node prints it (no `\\\\?\\` prefix on Windows).
pub(crate) async fn real_path(path: &str) -> io::Result<String> {
    let real = tokio::fs::canonicalize(path).await?;
    let text = real.to_string_lossy();
    Ok(match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    })
}

/// The store's and the repo scan's `canonical`: the real path, else the resolved one.
pub(crate) async fn canonicalize(candidate: &str) -> String {
    let absolute = resolve(candidate);
    real_path(&absolute).await.unwrap_or(absolute)
}

/// `text.replaceAll(path.sep, '/')`.
pub(crate) fn to_posix_separators(text: &str) -> String {
    text.replace(std::path::MAIN_SEPARATOR, "/")
}

/// JavaScript's default `sort()` order: UTF-16 code units.
pub(crate) fn js_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_should_contain_itself_and_its_children_but_not_a_sibling_prefix() {
        let root = std::env::temp_dir().join("pa-projects-paths");
        let root = root.to_string_lossy();
        assert!(path_contains(&root, &root));
        assert!(path_contains(&root, &format!("{root}/a/b")));
        assert!(!path_contains(&root, &format!("{root}-other")));
        assert!(!path_contains(&format!("{root}/a"), &root));
    }

    #[cfg(windows)]
    #[test]
    fn windows_containment_should_ignore_case_and_slash_style() {
        assert!(path_contains(r"C:\Work\Repo", "c:/work/repo/src"));
        assert!(path_contains("C:\\", r"C:\x"));
        assert!(!path_contains(r"C:\x", r"D:\x\y"));
        assert_eq!(to_path_key("C:/Work/A/"), r"c:\work\a");
    }

    #[test]
    fn an_empty_path_should_keep_an_empty_key() {
        assert_eq!(to_path_key(""), "");
    }
}
