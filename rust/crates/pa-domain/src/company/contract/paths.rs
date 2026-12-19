//! Lexical workspace-path checks (`classifyWorkspacePath`).

/// How a declared path fails to be a normalized workspace-relative path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PathProblem {
    Empty,
    Absolute,
    DrivePrefix,
    SegmentEmpty,
    Traversal,
    NotNormalized,
}

impl PathProblem {
    /// The suffix Node appends to an issue code (`…_path_<code>`, `…_cwd_<code>`).
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Absolute => "absolute",
            Self::DrivePrefix => "drive_prefix",
            Self::SegmentEmpty => "segment_empty",
            Self::Traversal => "traversal",
            Self::NotNormalized => "not_normalized",
        }
    }

    /// `PATH_PROBLEM_DETAIL`.
    pub(super) fn detail(self) -> &'static str {
        match self {
            Self::Empty => "is empty",
            Self::Absolute => "is absolute instead of workspace-relative",
            Self::DrivePrefix => "carries a drive prefix instead of being workspace-relative",
            Self::SegmentEmpty => "has an empty path segment",
            Self::Traversal => "contains a \".\" or \"..\" segment, which can leave the workspace",
            Self::NotNormalized => "is not a normalized workspace-relative path",
        }
    }
}

/// `classifyWorkspacePath`: lexical only; realpath, symlink and junction escapes are the
/// coordinator's check before dispatch.
pub(super) fn classify_workspace_path(raw: &str) -> Option<PathProblem> {
    if raw.is_empty() {
        return Some(PathProblem::Empty);
    }
    if raw != crate::company::session_files::js_trim(raw) {
        return Some(PathProblem::NotNormalized);
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Some(PathProblem::Absolute);
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Some(PathProblem::DrivePrefix);
    }
    // Control characters, NUL included, are never part of a declared path.
    if raw.contains('\\') || raw.chars().any(|c| c < '\u{20}' || c == '\u{7f}') {
        return Some(PathProblem::NotNormalized);
    }
    raw.split('/').find_map(|segment| match segment {
        "" => Some(PathProblem::SegmentEmpty),
        "." | ".." => Some(PathProblem::Traversal),
        _ if segment.contains(':') => Some(PathProblem::NotNormalized),
        _ => None,
    })
}
