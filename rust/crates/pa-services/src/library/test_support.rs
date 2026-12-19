//! Scratch directories for the unit tests of this slice.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A directory under the OS temp dir, removed when dropped.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "pa-library-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The directory as the string form the library works with.
    pub(crate) fn text(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    /// Writes `content` at `relative` (parents created).
    pub(crate) fn write(&self, relative: &str, content: &str) -> PathBuf {
        let target = self.0.join(relative);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("create parents");
        std::fs::write(&target, content).expect("write file");
        target
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
