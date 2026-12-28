//! `orchestra.json`: the conductors, their conversations and jobs. Written whole to a temporary file
//! that then takes the place of the old one, so a reader never sees half a file.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::conductor::Saved;
use crate::job::Made;

/// Windows refuses to replace a file another program holds open for a moment (a virus scanner).
const RENAME_TRIES: u32 = 50;
const RENAME_PAUSE: Duration = Duration::from_millis(20);

/// How old the last good copy may get before a save renews it.
const COPY_AGE: Duration = Duration::from_mins(10);
const COPY: &str = "bak";

const IN_USE: &str = "Orchestra đang mở ở nơi khác";

/// The file's content.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Content {
    /// Numbers the next conductor.
    pub next: u64,
    /// The conductors.
    pub orchestras: Vec<Saved>,
    /// Conductors the user removed: what they had elsewhere may be closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// Worktrees of conductors that are gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Made>,
}

/// The file.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    writing: Mutex<()>,
}

impl Store {
    /// The store at `path`; nothing is touched yet.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            writing: Mutex::new(()),
        }
    }

    /// Takes the file for one app at a time: a second one would overwrite what the first one saves.
    /// Held until the returned file is dropped.
    ///
    /// # Errors
    /// Another app holds it, or the folder cannot be written.
    pub fn lock(&self) -> io::Result<File> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let lock = File::create(beside(&self.path, "lock"))?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::Error::other(IN_USE),
            TryLockError::Error(error) => error,
        })?;
        Ok(lock)
    }

    /// What was saved; nothing when there is no file. A file that is not ours to read as JSON is
    /// moved aside first, so the next save cannot overwrite what the user may still want, and the
    /// last good copy takes its place.
    ///
    /// # Errors
    /// The file exists but cannot be read, or the corrupt one cannot be moved.
    pub fn load(&self) -> io::Result<Content> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Content::default()),
            Err(error) => return Err(error),
        };
        if let Ok(content) = serde_json::from_slice(&bytes) {
            self.keep_copy();
            return Ok(content);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let stamp = now.map_or(0, |since| since.as_millis());
        let aside = beside(&self.path, &format!("corrupt-{stamp}"));
        fs::rename(&self.path, &aside)?;
        eprintln!(
            "[Orchestra] the saved file is broken; it is kept as {}",
            aside.display()
        );
        Ok(self.last_copy())
    }

    /// The last good copy, put back as the file; nothing when there is none to read.
    fn last_copy(&self) -> Content {
        let text = fs::read_to_string(beside(&self.path, COPY)).unwrap_or_default();
        let Ok(content) = serde_json::from_str(&text) else {
            eprintln!("[Orchestra] no good copy either; starting empty");
            return Content::default();
        };
        eprintln!("[Orchestra] went back to the last good copy");
        if let Err(error) = put(&self.path, &text) {
            eprintln!("[Orchestra] could not put the copy back: {error}");
        }
        content
    }

    /// Copies the file, known to be good, beside itself. A failure never stops the app.
    fn keep_copy(&self) {
        let copied =
            fs::read_to_string(&self.path).and_then(|text| put(&beside(&self.path, COPY), &text));
        if let Err(error) = copied {
            eprintln!("[Orchestra] could not keep a copy: {error}");
        }
    }

    fn copy_is_old(&self) -> bool {
        let written = fs::metadata(beside(&self.path, COPY)).and_then(|copy| copy.modified());
        written
            .ok()
            .is_none_or(|at| at.elapsed().is_ok_and(|age| age >= COPY_AGE))
    }

    /// Replaces the file.
    ///
    /// # Errors
    /// The write failed; the old file is still whole.
    pub fn save(&self, content: &Content) -> io::Result<()> {
        let _one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = beside(
            &self.path,
            &format!("{}.tmp", pa_os::system::random_uuid()?),
        );
        let written = write_whole(&temporary, content);
        replace(&self.path, &temporary, written)?;
        if self.copy_is_old() {
            self.keep_copy();
        }
        Ok(())
    }
}

/// Puts `text` at `path` unless it is there already. Who reads meanwhile sees the old or the new
/// file, never a part.
pub(crate) fn put(path: &Path, text: &str) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    let temporary = beside(path, &format!("{}.tmp", pa_os::system::random_uuid()?));
    // Only the owner reads these: one of them holds the mailbox key.
    let written = create_private(&temporary)
        .and_then(|mut file| io::Write::write_all(&mut file, text.as_bytes()));
    replace(path, &temporary, written)
}

/// Moves `temporary` over `path` once `written`; it is gone afterwards either way.
fn replace(path: &Path, temporary: &Path, written: io::Result<()>) -> io::Result<()> {
    let result = written.and_then(|()| rename(temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 1;
    loop {
        match fs::rename(from, to) {
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied && tries < RENAME_TRIES =>
            {
                tries += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
            result => return result,
        }
    }
}

fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{ending}"));
    path.with_file_name(name)
}

fn write_whole(path: &Path, content: &Content) -> io::Result<()> {
    let bytes = serde_json::to_vec(content)?;
    let mut file = create_private(path)?;
    file.write_all(&bytes)?;
    file.sync_all()
}

/// A new file only its owner may read (on Windows the profile folder sees to that).
fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn what_is_written_is_for_the_owner_only() {
        let id = pa_os::system::random_uuid().unwrap();
        let path = std::env::temp_dir().join(format!("pa-put-{id}"));
        super::put(&path, "Bearer x").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        std::fs::remove_file(path).unwrap();
        assert_eq!(mode & 0o777, 0o600);
    }
}
