//! Bounded reading of the session files of other programs. Each line is one JSON value.

use std::fs::{self, File};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

/// Read from the start of a file to name it.
const HEAD_BYTES: u64 = 64 * 1024;
/// Read from the end of a file to show its conversation.
const TAIL_BYTES: u64 = 2 * 1024 * 1024;
/// Newest files looked at, of each program.
const MAX_FILES: usize = 200;

/// A session file and when it was last written.
pub(in crate::orchestra) struct Found {
    pub(in crate::orchestra) path: PathBuf,
    pub(in crate::orchestra) modified: SystemTime,
}

/// The newest `<root>/<folder>/*.jsonl`. A link is not followed.
pub(super) fn newest(root: &Path) -> Vec<Found> {
    let entries = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<Found> = entries(root)
        .filter(|dir| dir.file_type().is_ok_and(|kind| kind.is_dir()))
        .flat_map(|dir| entries(&dir.path()))
        .filter(|file| file.path().extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|file| {
            // Of the entry itself, so a link reads as a link and is left out.
            let meta = file.metadata().ok().filter(fs::Metadata::is_file)?;
            Some(Found {
                path: file.path(),
                modified: meta.modified().ok()?,
            })
        })
        .collect();
    found.sort_by_key(|file| std::cmp::Reverse(file.modified));
    found.truncate(MAX_FILES);
    found
}

fn values(path: &Path, from: u64, length: u64, cut: bool) -> Vec<Value> {
    let read = || {
        let mut file = File::open(path).ok()?;
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut bytes = Vec::new();
        file.take(length).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };
    let bytes = read().unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    // What was cut through is not JSON and drops out; so does the first line of a tail.
    text.lines()
        .skip(usize::from(cut))
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// The lines at the start of a file.
pub(super) fn head(path: &Path) -> Vec<Value> {
    values(path, 0, HEAD_BYTES, false)
}

/// The lines at the end of a file.
pub(super) fn tail(path: &Path) -> Vec<Value> {
    let size = fs::metadata(path).map_or(0, |meta| meta.len());
    let from = size.saturating_sub(TAIL_BYTES);
    values(path, from, TAIL_BYTES, from > 0)
}
