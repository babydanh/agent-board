//! Where the Node executable and `dist/cli.js` are: bundled resources in an
//! installed app, PATH `node` and the repository's `dist/cli.js` in dev.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// `node.exe` inside the resource dir (staged by `stage-resources.mjs`).
#[cfg(windows)]
pub const BUNDLED_NODE: &str = "node/node.exe";
/// `node` inside the resource dir (staged by `stage-resources.mjs`).
#[cfg(not(windows))]
pub const BUNDLED_NODE: &str = "node/node";
/// The board as `npm install` lays it out, so `dist/cli.js` finds its
/// dependencies in the `node_modules` above it.
pub const BUNDLED_CLI_JS: &str = "board/node_modules/pixel-agents/dist/cli.js";

/// The two paths the host needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardPaths {
    pub node: OsString,
    pub script: PathBuf,
}

/// Each file from the resource dir when it is there, else the dev fallback
/// (`node` on PATH, `repo_cli_js`). The build script leaves empty staging
/// folders in dev builds, so "folder exists" is not enough: the file must.
pub fn resolve(resource_dir: Option<&Path>, repo_cli_js: &Path) -> BoardPaths {
    let bundled = |relative: &str| {
        resource_dir
            .map(|dir| dir.join(relative))
            .filter(|path| path.is_file())
    };
    BoardPaths {
        node: bundled(BUNDLED_NODE).map_or_else(|| OsString::from("node"), PathBuf::into_os_string),
        script: bundled(BUNDLED_CLI_JS).unwrap_or_else(|| repo_cli_js.to_path_buf()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("pa-desktop-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn touch(&self, relative: &str) {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const REPO_CLI: &str = "repo/dist/cli.js";

    #[test]
    fn uses_the_bundled_node_and_board_when_present() {
        let dir = TempDir::new("full");
        dir.touch(BUNDLED_NODE);
        dir.touch(BUNDLED_CLI_JS);
        let paths = resolve(Some(&dir.0), Path::new(REPO_CLI));
        assert_eq!(
            paths,
            BoardPaths {
                node: dir.0.join(BUNDLED_NODE).into_os_string(),
                script: dir.0.join(BUNDLED_CLI_JS)
            }
        );
    }

    #[test]
    fn falls_back_to_path_node_and_repo_dist_without_a_resource_dir() {
        let paths = resolve(None, Path::new(REPO_CLI));
        assert_eq!(
            paths,
            BoardPaths {
                node: OsString::from("node"),
                script: PathBuf::from(REPO_CLI)
            }
        );
    }

    #[test]
    fn falls_back_per_file_when_the_bundle_is_incomplete() {
        let dir = TempDir::new("partial");
        dir.touch(BUNDLED_NODE);
        let paths = resolve(Some(&dir.0), Path::new(REPO_CLI));
        assert_eq!(
            paths,
            BoardPaths {
                node: dir.0.join(BUNDLED_NODE).into_os_string(),
                script: PathBuf::from(REPO_CLI)
            }
        );
    }

    #[test]
    fn empty_staging_folders_mean_dev_fallback() {
        let dir = TempDir::new("empty");
        std::fs::create_dir_all(dir.0.join("node")).unwrap();
        std::fs::create_dir_all(dir.0.join("board")).unwrap();
        let paths = resolve(Some(&dir.0), Path::new(REPO_CLI));
        assert_eq!(
            paths,
            BoardPaths {
                node: OsString::from("node"),
                script: PathBuf::from(REPO_CLI)
            }
        );
    }
}
