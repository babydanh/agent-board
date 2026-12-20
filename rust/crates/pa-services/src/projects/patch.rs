//! The unified patch git prints for one diff (`parsePatch` of `projectDiffEngine.ts`), split
//! into files and hunks; a path that could point outside the checkout is dropped.

use serde::Serialize;

/// `ProjectDiffHunk`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct DiffHunk {
    pub(crate) header: String,
    pub(crate) content: String,
}

/// `ProjectDiffFile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiffFile {
    pub(crate) path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) old_path: Option<String>,
    pub(crate) status: String,
    pub(crate) additions: i64,
    pub(crate) deletions: i64,
    pub(crate) author: String,
    pub(crate) hunks: Vec<DiffHunk>,
}

/// A relative path git printed, refused when it could point outside the checkout.
pub(crate) fn safe_relative(path: &str) -> bool {
    if path.is_empty() || path.contains('\0') || path.starts_with('/') {
        return false;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    !path.split(['\\', '/']).any(|part| part == "..")
}

/// Unquotes a path git printed in C-style quotes (only when it holds special characters).
fn unquote(raw: &str) -> String {
    if !(raw.starts_with('"') && raw.ends_with('"')) {
        return raw.to_owned();
    }
    let inner = raw.get(1..raw.len() - 1).unwrap_or_default();
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.clone().next() {
            Some(next @ ('"' | '\\' | 't' | 'n')) => {
                chars.next();
                out.push(match next {
                    't' => '\t',
                    'n' => '\n',
                    other => other,
                });
            }
            _ => out.push(ch),
        }
    }
    out
}

/// `diff --git a/X b/X` header path when both sides are the same file.
fn header_path(line: &str) -> Option<String> {
    let rest = line.strip_prefix("diff --git ")?;
    if rest.starts_with('"') {
        // `/^"a\/(.*)" "b\/(.*)"$/`: the first group is greedy, so the last separator splits.
        let (left, right) = rest.rsplit_once("\" \"b/")?;
        left.strip_prefix("\"a/")?;
        let path = right.strip_suffix('"')?;
        return Some(unquote(&format!("\"{path}\"")));
    }
    // "a/<p> b/<p>": both halves have the same length when the path did not change.
    let units: Vec<u16> = rest.encode_utf16().collect();
    if units.len().is_multiple_of(2) {
        return None;
    }
    let half = (units.len() - 1) / 2;
    let left = String::from_utf16_lossy(&units[..half]);
    let right = String::from_utf16_lossy(&units[half + 1..]);
    match (left.strip_prefix("a/"), right.strip_prefix("b/")) {
        (Some(a), Some(b)) if a == b => Some(b.to_owned()),
        _ => None,
    }
}

/// Splits a unified patch into files and hunks. A cut-off last file is dropped when truncated.
pub(crate) fn parse_patch(patch: &str, truncated: bool) -> Vec<DiffFile> {
    let mut blocks: Vec<String> = Vec::new();
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            blocks.push(String::new());
        }
        if let Some(block) = blocks.last_mut() {
            block.push_str(line);
        }
    }
    if truncated {
        blocks.pop();
    }
    blocks
        .iter()
        .filter_map(|block| parse_block(block))
        .collect()
}

#[derive(Default)]
struct BlockState {
    path: Option<String>,
    old_path: Option<String>,
    status: &'static str,
    hunks: Vec<DiffHunk>,
    additions: i64,
    deletions: i64,
    current: Option<(String, Vec<String>)>,
}

impl BlockState {
    fn hunk_line(&mut self, line: &str) {
        if line.starts_with("@@") {
            if let Some((header, body)) = self.current.take() {
                self.hunks.push(DiffHunk {
                    header,
                    content: body.join("\n"),
                });
            }
            self.current = Some((line.to_owned(), Vec::new()));
            return;
        }
        if line.starts_with('+') {
            self.additions += 1;
        } else if line.starts_with('-') {
            self.deletions += 1;
        }
        if let Some((_, body)) = &mut self.current {
            body.push(line.to_owned());
        }
    }

    fn header_line(&mut self, line: &str) {
        if line.starts_with("@@") {
            self.current = Some((line.to_owned(), Vec::new()));
        } else if line.starts_with("new file mode") {
            self.status = "added";
        } else if line.starts_with("deleted file mode") {
            self.status = "deleted";
        } else if let Some(from) = line.strip_prefix("rename from ") {
            self.old_path = Some(unquote(from));
            self.status = "renamed";
        } else if let Some(to) = line.strip_prefix("rename to ") {
            self.path = Some(unquote(to));
        } else if let Some(from) = line.strip_prefix("copy from ") {
            self.old_path = Some(unquote(from));
            self.status = "copied";
        } else if let Some(to) = line.strip_prefix("copy to ") {
            self.path = Some(unquote(to));
        } else {
            self.side_line(line);
        }
    }

    fn side_line(&mut self, line: &str) {
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            self.status = "binary";
        } else if let Some(new) = line
            .strip_prefix("+++ ")
            .filter(|_| line != "+++ /dev/null")
        {
            self.path = Some(strip_prefix(unquote(new), "b/"));
        } else if let Some(old) = line
            .strip_prefix("--- ")
            .filter(|_| line != "--- /dev/null")
            && self.path.is_none()
        {
            self.path = Some(strip_prefix(unquote(old), "a/"));
        }
    }
}

fn parse_block(block: &str) -> Option<DiffFile> {
    let trimmed = block.strip_suffix('\n').unwrap_or(block);
    let mut lines = trimmed.split('\n');
    let mut state = BlockState {
        path: header_path(lines.next()?),
        status: "modified",
        ..BlockState::default()
    };
    for line in lines {
        if state.current.is_some() {
            state.hunk_line(line);
        } else {
            state.header_line(line);
        }
    }
    if let Some((header, body)) = state.current.take() {
        state.hunks.push(DiffHunk {
            header,
            content: body.join("\n"),
        });
    }
    let path = state.path.filter(|path| safe_relative(path))?;
    if state
        .old_path
        .as_deref()
        .is_some_and(|old| !safe_relative(old))
    {
        return None;
    }
    Some(DiffFile {
        path,
        old_path: state.old_path,
        status: state.status.to_owned(),
        additions: state.additions,
        deletions: state.deletions,
        author: String::new(),
        hunks: state.hunks,
    })
}

fn strip_prefix(value: String, prefix: &str) -> String {
    match value.strip_prefix(prefix) {
        Some(rest) => rest.to_owned(),
        None => value,
    }
}
