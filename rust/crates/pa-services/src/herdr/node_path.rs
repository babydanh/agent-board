//! The few `node:path` operations the link's output depends on, with Node's
//! lexical rules for the platform it runs on (win32 or posix), so paths reach
//! the board spelled exactly as the Node link spells them.

/// Path rules: Windows accepts `/` and `\\` and has drive prefixes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Windows,
    Posix,
}

impl Style {
    /// The rules of this platform.
    pub(crate) const NATIVE: Self = if cfg!(windows) {
        Self::Windows
    } else {
        Self::Posix
    };

    fn separator(self) -> char {
        match self {
            Self::Windows => '\\',
            Self::Posix => '/',
        }
    }

    fn is_separator(self, c: char) -> bool {
        c == '/' || (self == Self::Windows && c == '\\')
    }

    /// Splits a Windows drive (`C:`) or UNC share (`\\\\host\\share`) prefix off.
    fn prefix(self, path: &str) -> (&str, &str) {
        if self == Self::Posix {
            return ("", path);
        }
        let bytes = path.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            return path.split_at(2);
        }
        let mut chars = path.chars();
        let unc = matches!((chars.next(), chars.next()), (Some(a), Some(b)) if self.is_separator(a) && self.is_separator(b));
        if unc {
            let rest = &path[2..];
            let parts: Vec<&str> = rest.splitn(3, |c| self.is_separator(c)).collect();
            if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
                let end = 2 + parts[0].len() + 1 + parts[1].len();
                return path.split_at(end);
            }
        }
        ("", path)
    }
}

/// Whether `path` is absolute (`path.isAbsolute`).
pub(crate) fn is_absolute(style: Style, path: &str) -> bool {
    let (prefix, rest) = style.prefix(path);
    let rooted = rest.chars().next().is_some_and(|c| style.is_separator(c));
    rooted || (prefix.len() > 2 && style == Style::Windows)
}

/// `path.resolve(base, path)`: `path` against `base` (made absolute against the
/// process's directory when it is not), normalized, without a trailing separator.
pub(crate) fn resolve(style: Style, base: &str, path: &str) -> String {
    let (prefix, rest) = style.prefix(path);
    let joined = if is_absolute(style, path) {
        if prefix.is_empty() {
            // Rooted without a drive: Windows keeps the drive of the base.
            format!("{}{rest}", style.prefix(&absolute_base(style, base)).0)
        } else {
            path.to_owned()
        }
    } else {
        format!("{}{}{path}", absolute_base(style, base), style.separator())
    };
    normalize(style, &joined)
}

fn absolute_base(style: Style, base: &str) -> String {
    if is_absolute(style, base) {
        return base.to_owned();
    }
    let cwd = std::env::current_dir().map_or_default(|dir| dir.to_string_lossy().into_owned());
    format!("{cwd}{}{base}", style.separator())
}

/// Lexical normalization of an absolute path: one separator style, no `.`/`..`,
/// no empty or trailing segments; the root keeps its separator.
fn normalize(style: Style, path: &str) -> String {
    let (prefix, rest) = style.prefix(path);
    let mut segments: Vec<&str> = Vec::new();
    for segment in rest.split(|c| style.is_separator(c)) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let prefix = if style == Style::Windows {
        prefix.replace('/', "\\")
    } else {
        prefix.to_owned()
    };
    let sep = style.separator().to_string();
    format!("{prefix}{sep}{}", segments.join(&sep))
}

/// `path.basename(path)`: the last segment, trailing separators ignored.
pub(crate) fn basename(style: Style, path: &str) -> &str {
    let (_, rest) = style.prefix(path);
    let trimmed = rest.trim_end_matches(|c| style.is_separator(c));
    trimmed
        .rsplit(|c| style.is_separator(c))
        .next()
        .unwrap_or_default()
}

/// `path.basename(path, ext)`: the last segment without `ext` when it ends with it.
pub(crate) fn basename_without<'a>(style: Style, path: &'a str, ext: &str) -> &'a str {
    let base = basename(style, path);
    match base.strip_suffix(ext) {
        Some(stem) if !stem.is_empty() => stem,
        _ => base,
    }
}

/// `path.dirname` of a normalized absolute path.
pub(crate) fn dirname(style: Style, path: &str) -> String {
    let (prefix, rest) = style.prefix(path);
    let trimmed = rest.trim_end_matches(|c| style.is_separator(c));
    match trimmed.rfind(|c| style.is_separator(c)) {
        Some(0) | None => format!("{prefix}{}", style.separator()),
        Some(cut) => format!("{prefix}{}", &trimmed[..cut]),
    }
}

/// `path.join` of plain segments (no `..`), as the socket path resolution uses it.
pub(crate) fn join(style: Style, parts: &[&str]) -> String {
    let sep = style.separator();
    let mut joined = String::new();
    for part in parts.iter().filter(|part| !part.is_empty()) {
        if !joined.is_empty() && !joined.ends_with(|c| style.is_separator(c)) {
            joined.push(sep);
        }
        joined.push_str(part);
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_should_turn_git_forward_slashes_into_windows_separators() {
        assert_eq!(
            resolve(Style::Windows, r"C:\work", "C:/repo/sub/"),
            r"C:\repo\sub"
        );
    }

    #[test]
    fn resolve_should_join_a_relative_git_dir_to_the_cwd() {
        assert_eq!(
            resolve(Style::Windows, r"V:\repo\.worktrees\x", ".git"),
            r"V:\repo\.worktrees\x\.git"
        );
    }

    #[test]
    fn resolve_should_apply_parent_segments_on_posix() {
        assert_eq!(
            resolve(Style::Posix, "/home/me/repo", "../other/.git"),
            "/home/me/other/.git"
        );
    }

    #[test]
    fn resolve_should_keep_the_root_separator() {
        assert_eq!(resolve(Style::Windows, r"C:\x", "C:/"), r"C:\");
    }

    #[test]
    fn basename_should_read_both_separators_on_windows() {
        assert_eq!(
            basename(Style::Windows, "C:/omp/sessions\\a.jsonl"),
            "a.jsonl"
        );
    }

    #[test]
    fn basename_without_should_strip_only_a_matching_extension() {
        assert_eq!(
            basename_without(Style::Posix, "/s/a_b.jsonl", ".jsonl"),
            "a_b"
        );
    }

    #[test]
    fn dirname_should_stop_at_the_root() {
        assert_eq!(dirname(Style::Windows, r"C:\.git"), r"C:\");
    }

    #[test]
    fn a_unc_path_should_be_absolute() {
        assert!(is_absolute(Style::Windows, r"\\host\share\x"));
    }

    #[test]
    fn a_drive_relative_path_should_not_be_absolute() {
        assert!(!is_absolute(Style::Windows, "C:x"));
    }
}
