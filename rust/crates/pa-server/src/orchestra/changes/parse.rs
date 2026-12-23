//! Reading what git printed.

use std::io::Read;
use std::path::{Path, PathBuf};

use pa_orchestra::contract::changes::{ChangedFile, DiffPage, FileState, Hunk};

use super::git::Output;

/// Untracked files longer than this are not counted.
const MAX_COUNTED_BYTES: u64 = 1024 * 1024;
const MAX_LINE_CHARS: usize = 2000;
/// A long hunk comes in pieces of at most this many lines and bytes, as sent.
const PIECE_LINES: usize = 400;
const PIECE_BYTES: usize = 60 * 1024;
/// With one more piece still under the largest message.
const PAGE_BYTES: usize = 120 * 1024;

/// The folder of the worktree that has `branch` checked out, from `worktree list --porcelain`.
pub(super) fn worktree_of(list: &str, branch: &str) -> Option<PathBuf> {
    let wanted = format!("branch refs/heads/{branch}");
    let block = list
        .split("\n\n")
        .find(|block| block.lines().any(|line| line == wanted))?;
    block
        .lines()
        .next()?
        .strip_prefix("worktree ")
        .map(PathBuf::from)
}

/// The files of `--name-status -z`, with the line counts of `--numstat -z`.
pub(super) fn files(states: &str, counts: &str) -> Vec<ChangedFile> {
    let mut fields = states.split_terminator('\0');
    let mut files = Vec::new();
    while let (Some(state), Some(mut path)) = (fields.next(), fields.next()) {
        let mut from = None;
        let state = match state.chars().next() {
            Some('R' | 'C') => {
                let Some(new) = fields.next() else { break };
                from = Some(path.to_owned());
                path = new;
                FileState::Renamed
            }
            Some('A') => FileState::Added,
            Some('D') => FileState::Deleted,
            _ => FileState::Modified,
        };
        files.push(ChangedFile {
            path: path.to_owned(),
            from,
            state,
            added: None,
            removed: None,
        });
    }
    count(&mut files, counts);
    files
}

/// `added TAB removed TAB path`; a rename has no path there but two fields after. "-" is binary.
fn count(files: &mut [ChangedFile], counts: &str) {
    let mut fields = counts.split_terminator('\0');
    while let Some(entry) = fields.next() {
        let mut parts = entry.splitn(3, '\t');
        let (Some(added), Some(removed), Some(mut path)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if path.is_empty() {
            let (_, new) = (fields.next(), fields.next());
            path = new.unwrap_or_default();
        }
        if let Some(file) = files.iter_mut().find(|file| file.path == path) {
            file.added = added.parse().ok();
            file.removed = removed.parse().ok();
        }
    }
}

/// The lines of a small text file; `None` for anything else, links included.
pub(super) fn lines_of(path: &Path) -> Option<u32> {
    let kind = std::fs::symlink_metadata(path).ok()?;
    if !kind.is_file() || kind.len() > MAX_COUNTED_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_COUNTED_BYTES).read_to_end(&mut bytes).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    u32::try_from(bytes.split_inclusive(|byte| *byte == b'\n').count()).ok()
}

/// The page of one file's diff that starts at piece `after`.
pub(super) fn page(diff: &Output, after: Option<&str>) -> DiffPage {
    let (mut pieces, binary) = pieces(&diff.text);
    let start = after.and_then(|after| after.parse().ok()).unwrap_or(0);
    let start = usize::min(start, pieces.len());
    let (mut end, mut bytes) = (start, 0);
    while end < pieces.len() && bytes < PAGE_BYTES {
        bytes += pieces[end].1;
        end += 1;
    }
    let next = (end < pieces.len()).then(|| end.to_string());
    DiffPage {
        items: pieces.drain(start..end).map(|(hunk, _)| hunk).collect(),
        truncated: (diff.cut && next.is_none()).then_some(true),
        next,
        binary: binary.then_some(true),
    }
}

/// The hunks, long ones cut up, each with its size as sent; and whether the file is binary.
fn pieces(diff: &str) -> (Vec<(Hunk, usize)>, bool) {
    let mut pieces: Vec<(Hunk, usize)> = Vec::new();
    let (mut inside, mut binary) = (false, false);
    for line in diff.lines() {
        if line.starts_with("@@") {
            pieces.push((hunk(line), line.len()));
            inside = true;
        } else if line.starts_with("diff --git") {
            inside = false;
        } else if !inside {
            binary = binary || line.starts_with("Binary files");
        } else if line.starts_with([' ', '+', '-'])
            && let Some((last, bytes)) = pieces.last_mut()
        {
            let line: String = line.chars().take(MAX_LINE_CHARS).collect();
            let size = serde_json::to_string(&line).map_or(line.len(), |sent| sent.len());
            if last.lines.len() >= PIECE_LINES || *bytes + size > PIECE_BYTES {
                let header = last.header.clone();
                let length = header.len() + size;
                let mut piece = hunk(&header);
                piece.lines.push(line);
                pieces.push((piece, length));
            } else {
                last.lines.push(line);
                *bytes += size;
            }
        }
    }
    (pieces, binary)
}

fn hunk(header: &str) -> Hunk {
    Hunk {
        header: header.chars().take(MAX_LINE_CHARS).collect(),
        lines: Vec::new(),
    }
}

/// A diff without the files that hold secrets: a chosen path also matches what is under it.
pub(super) fn without_secrets(diff: &str) -> String {
    let mut keep = true;
    let mut shown = String::new();
    for line in diff.split_inclusive('\n') {
        if let Some(header) = line.strip_prefix("diff --git ") {
            let mut names = header.split([' ', '"']);
            keep = !names.any(|name| super::names_secret(name.trim_end()));
        }
        if keep {
            shown.push_str(line);
        }
    }
    shown
}

#[cfg(test)]
mod secret_tests {
    #[test]
    fn a_secret_file_beside_the_chosen_one_is_left_out_of_a_diff() {
        let text = "diff --git a/config/app.yml b/config/app.yml\n+a: 1\n\
                    diff --git a/config/.env b/config/.env\n+KEY=1\n";
        let shown = super::without_secrets(text);
        assert_eq!(
            shown,
            "diff --git a/config/app.yml b/config/app.yml\n+a: 1\n"
        );
    }
}
