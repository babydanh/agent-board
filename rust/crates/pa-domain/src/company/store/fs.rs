//! The file-system boundary of the company modules. `pa-domain` does no IO itself (design §4,
//! `clippy.toml`): the host passes an implementation (the real one belongs in `pa-os`; tests
//! use `std_fs::StdFs`).

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// File operations the company store, session log and readers need, each with Node's
/// durability (synced writes, atomic rename). A missing file is an `io::ErrorKind::NotFound`.
pub trait FileStore {
    /// Whole file.
    ///
    /// # Errors
    /// Any IO error; `NotFound` for a missing file.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// Up to `len` bytes from `offset` (fewer at the end of the file).
    ///
    /// # Errors
    /// Any IO error.
    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Vec<u8>>;
    /// File size in bytes.
    ///
    /// # Errors
    /// Any IO error.
    fn len(&self, path: &Path) -> io::Result<u64>;
    /// True for an existing regular file.
    fn is_file(&self, path: &Path) -> bool;
    /// True for an existing directory.
    fn is_dir(&self, path: &Path) -> bool;
    /// `lstat` succeeded: something is at `path` itself, a final link not followed, so a
    /// dangling link, a FIFO or a device counts as present.
    fn exists_no_follow(&self, path: &Path) -> bool;
    /// `realpath`: an absolute path with links resolved and no verbatim prefix.
    ///
    /// # Errors
    /// Any IO error; `NotFound` for a missing path.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    /// `mkdir -p`.
    ///
    /// # Errors
    /// Any IO error.
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;
    /// Creates a new file (fails if it exists), writes and syncs it (Node's `'wx'`).
    ///
    /// # Errors
    /// Any IO error; `AlreadyExists` when the file exists.
    fn write_new_synced(&self, path: &Path, data: &[u8]) -> io::Result<()>;
    /// Creates or truncates, writes and syncs (Node's `'w'`).
    ///
    /// # Errors
    /// Any IO error.
    fn write_synced(&self, path: &Path, data: &[u8]) -> io::Result<()>;
    /// Appends and syncs, creating the file if needed (Node's `'a'`).
    ///
    /// # Errors
    /// Any IO error.
    fn append_synced(&self, path: &Path, data: &[u8]) -> io::Result<()>;
    /// Truncates an existing file to `len` and syncs it.
    ///
    /// # Errors
    /// Any IO error.
    fn truncate_synced(&self, path: &Path, len: u64) -> io::Result<()>;
    /// Replaces `to` with `from` atomically.
    ///
    /// # Errors
    /// Any IO error.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Names (not paths) of the entries of a directory, in the order the OS lists them.
    ///
    /// # Errors
    /// Any IO error; `NotFound` for a missing directory.
    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>>;
    /// Last modification time of a file or directory.
    ///
    /// # Errors
    /// Any IO error.
    fn modified(&self, path: &Path) -> io::Result<SystemTime>;
    /// Deletes a file.
    ///
    /// # Errors
    /// Any IO error; `NotFound` for a missing file.
    fn remove_file(&self, path: &Path) -> io::Result<()>;
}

impl<T: FileStore + ?Sized> FileStore for &T {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        (**self).read(path)
    }
    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        (**self).read_range(path, offset, len)
    }
    fn len(&self, path: &Path) -> io::Result<u64> {
        (**self).len(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        (**self).is_file(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        (**self).is_dir(path)
    }
    fn exists_no_follow(&self, path: &Path) -> bool {
        (**self).exists_no_follow(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        (**self).canonicalize(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        (**self).create_dir_all(path)
    }
    fn write_new_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        (**self).write_new_synced(path, data)
    }
    fn write_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        (**self).write_synced(path, data)
    }
    fn append_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        (**self).append_synced(path, data)
    }
    fn truncate_synced(&self, path: &Path, len: u64) -> io::Result<()> {
        (**self).truncate_synced(path, len)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        (**self).rename(from, to)
    }
    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        (**self).list_dir(path)
    }
    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        (**self).modified(path)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        (**self).remove_file(path)
    }
}
