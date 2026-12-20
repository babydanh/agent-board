//! The production [`FileStore`] of the company store (left over from 3.9):
//! pa-domain stays IO-free and its own `StdFs` is test-only.
//!
//! Scope: a zero-sized handle, one per store; no state.

use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use pa_domain::company::store::FileStore;

/// [`FileStore`] over `std::fs`.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsFs;

/// `fs.realpath` never returns Windows' `\\?\` form; `std::fs::canonicalize` does.
fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    text.strip_prefix(r"\\?\")
        .map_or_else(|| path.to_path_buf(), PathBuf::from)
}

fn synced(mut file: std::fs::File, data: &[u8]) -> io::Result<()> {
    file.write_all(data)?;
    file.sync_all()
}

impl FileStore for OsFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut buffer = Vec::with_capacity(len);
        file.take(len as u64).read_to_end(&mut buffer)?;
        Ok(buffer)
    }
    fn len(&self, path: &Path) -> io::Result<u64> {
        Ok(std::fs::metadata(path)?.len())
    }
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }
    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }
    fn exists_no_follow(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path).map(|p| strip_verbatim(&p))
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }
    fn write_new_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        synced(
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?,
            data,
        )
    }
    fn write_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        synced(std::fs::File::create(path)?, data)
    }
    fn append_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        synced(
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(path)?,
            data,
        )
    }
    fn truncate_synced(&self, path: &Path, len: u64) -> io::Result<()> {
        let file = std::fs::OpenOptions::new().write(true).open(path)?;
        file.set_len(len)?;
        file.sync_all()
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }
    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        std::fs::read_dir(path)?
            .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect()
    }
    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        std::fs::metadata(path)?.modified()
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exists_no_follow_sees_a_file_and_not_a_missing_path() {
        let dir = std::env::temp_dir().join(format!(
            "pa-osfs-{}",
            crate::discovery::random_uuid().unwrap_or_default()
        ));
        OsFs.create_dir_all(&dir).expect("dir");
        let file = dir.join("a.txt");
        OsFs.write_new_synced(&file, b"x").expect("write");
        assert!(OsFs.exists_no_follow(&file));
        assert!(!OsFs.exists_no_follow(&dir.join("missing")));
        assert_eq!(OsFs.read_range(&file, 0, 10).expect("range"), b"x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_link_still_exists_without_following_it() {
        let dir = std::env::temp_dir().join(format!(
            "pa-osfs-{}",
            crate::discovery::random_uuid().unwrap_or_default()
        ));
        OsFs.create_dir_all(&dir).expect("dir");
        let link = dir.join("link");
        std::os::unix::fs::symlink(dir.join("nowhere"), &link).expect("link");
        assert!(OsFs.exists_no_follow(&link));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn canonical_paths_carry_no_verbatim_prefix() {
        let real = OsFs.canonicalize(&std::env::temp_dir()).expect("temp");
        assert!(
            !real.to_string_lossy().starts_with(r"\\?\"),
            "{}",
            real.display()
        );
    }
}
