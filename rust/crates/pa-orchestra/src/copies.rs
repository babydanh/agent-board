//! The app's own copy of each session file: Claude Code removes old ones by itself, and a session
//! that is gone cannot be resumed. Compressed, readable by the user only, and capped. Nothing of
//! the user's settings is read or written.

use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

/// Room for all the copies together.
pub(crate) const CAP: u64 = 200 * 1024 * 1024;
/// A bigger session file is not copied.
const MAX_SOURCE: u64 = 100 * 1024 * 1024;

/// Where Claude Code keeps the transcript of a session started in `folder`.
pub(crate) fn transcript(claude_home: &Path, folder: &str, session: &str) -> PathBuf {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    let name: String = folder.chars().map(plain).collect();
    claude_home
        .join("projects")
        .join(name)
        .join(format!("{session}.jsonl"))
}

/// A session id names a file: nothing that walks out of its folder.
fn is_name(session: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    !session.is_empty() && session.chars().all(plain)
}

fn private(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Copies the session as it is now into `into`, then drops the oldest copies over `cap`.
pub(crate) fn keep(claude_home: &Path, folder: &str, session: &str, into: &Path, cap: u64) {
    if !is_name(session) {
        return;
    }
    let source = transcript(claude_home, folder, session);
    let size = std::fs::metadata(&source).map(|found| found.len());
    if !size.is_ok_and(|size| size <= MAX_SOURCE) {
        return;
    }
    let copy = into.join(format!("{session}.jsonl.gz"));
    if pack(&source, &copy).is_err() {
        eprintln!("[Orchestra] a session file was not copied");
    }
    prune(into, cap);
}

fn pack(source: &Path, copy: &Path) -> io::Result<()> {
    if let Some(folder) = copy.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let next = copy.with_extension("tmp");
    let _ = std::fs::remove_file(&next);
    let mut packed = GzEncoder::new(private(&next)?, Compression::default());
    io::copy(&mut File::open(source)?, &mut packed)?;
    packed.finish()?.sync_all()?;
    std::fs::rename(next, copy)
}

/// Puts a session file back where Claude Code looks for it, when it is gone from there.
pub(crate) fn restore(claude_home: &Path, folder: &str, session: &str, from: &Path) {
    if !is_name(session) {
        return;
    }
    let target = transcript(claude_home, folder, session);
    let copy = File::open(from.join(format!("{session}.jsonl.gz")));
    let (false, Ok(copy)) = (target.exists(), copy) else {
        return;
    };
    let unpacked = || -> io::Result<()> {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = Vec::new();
        GzDecoder::new(copy)
            .take(MAX_SOURCE)
            .read_to_end(&mut text)?;
        private(&target)?.write_all(&text)
    };
    if unpacked().is_err() {
        eprintln!("[Orchestra] a session file was not put back");
    }
}

fn prune(folder: &Path, cap: u64) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut copies: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let found = entry.metadata().ok()?;
            Some((found.modified().ok()?, found.len(), entry.path()))
        })
        .collect();
    // Newest first: what no longer fits is the oldest.
    copies.sort_by_key(|copy| std::cmp::Reverse(copy.0));
    let mut used = 0;
    for (_, size, path) in copies {
        used += size;
        if used > cap {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pa-copies-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(home: &Path, session: &str, text: &str) -> PathBuf {
        let file = transcript(home, "/work/a.b", session);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        file
    }

    #[test]
    fn a_session_is_kept_compressed_for_its_owner_and_put_back_when_gone() {
        let root = temp("keep");
        let (home, into) = (root.join("claude"), root.join("copies"));
        let text = "{\"type\":\"user\"}\n".repeat(200);
        let file = write(&home, "s1", &text);
        assert!(file.ends_with("projects/-work-a-b/s1.jsonl"));
        keep(&home, "/work/a.b", "s1", &into, 1 << 20);
        let copy = into.join("s1.jsonl.gz");
        assert!(std::fs::metadata(&copy).unwrap().len() < text.len() as u64 / 4);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // What is there is never written over; what is gone comes back.
        std::fs::write(&file, "newer").unwrap();
        restore(&home, "/work/a.b", "s1", &into);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newer");
        std::fs::remove_file(&file).unwrap();
        restore(&home, "/work/a.b", "s1", &into);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_oldest_copies_go_when_the_room_is_full() {
        let root = temp("cap");
        let (home, into) = (root.join("claude"), root.join("copies"));
        for (at, session) in ["s1", "s2", "s3"].iter().enumerate() {
            write(&home, session, "x\n");
            keep(&home, "/work/a.b", session, &into, 1 << 20);
            let copy = std::fs::File::options()
                .append(true)
                .open(into.join(format!("{session}.jsonl.gz")))
                .unwrap();
            let when = std::time::SystemTime::UNIX_EPOCH
                + std::time::Duration::from_secs(1000 + at as u64);
            copy.set_modified(when).unwrap();
        }
        let one = std::fs::metadata(into.join("s3.jsonl.gz")).unwrap().len();
        write(&home, "s3", "x\n");
        keep(&home, "/work/a.b", "s3", &into, one * 2);
        assert!(!into.join("s1.jsonl.gz").exists());
        assert!(into.join("s2.jsonl.gz").exists() && into.join("s3.jsonl.gz").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_name_that_is_a_path_is_left_alone() {
        let root = temp("path");
        let (home, into) = (root.join("claude"), root.join("copies"));
        write(&home, "s1", "x\n");
        keep(&home, "/work/a.b", "../-work-a-b/s1", &into, 1 << 20);
        assert!(!into.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
