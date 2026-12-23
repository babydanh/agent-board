//! Where the parts of the Board are: bundled in an installed app; in a debug build, also the
//! repository's `dist`.

use std::path::{Path, PathBuf};

/// The Board's `dist` inside the resource folder (`tauri.conf.json`).
const BUNDLED: &str = "board";
/// The page that opens; its folder is the page's.
const PAGE: &str = "webview/canvas.html";
/// The engine's program, beside the app's own (`tauri.bundle.json`; cargo puts both in one folder).
const ENGINE: &str = if cfg!(windows) {
    "pixel-agents.exe"
} else {
    "pixel-agents"
};
/// The build machine's path, so a release build never uses it.
#[cfg(debug_assertions)]
const REPOSITORY: Option<&str> = Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../dist"));
#[cfg(not(debug_assertions))]
const REPOSITORY: Option<&str> = None;

/// The Board's `dist` folder.
pub fn find(resources: Option<&Path>) -> Result<PathBuf, String> {
    let bundled = resources.map(|dir| dir.join(BUNDLED));
    [bundled, REPOSITORY.map(PathBuf::from)]
        .into_iter()
        .flatten()
        .find(|dir| dir.join(PAGE).is_file())
        .ok_or_else(|| "Bản cài này thiếu giao diện. Hãy cài lại app.".to_owned())
}

/// The Board engine's program.
pub fn engine() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map(|app| app.with_file_name(ENGINE))
        .ok()
        .filter(|program| program.is_file())
        .ok_or_else(|| "Bản cài này thiếu Board. Hãy cài lại app.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_page_comes_first() {
        let root = std::env::temp_dir().join(format!("orchestra-page-{}", std::process::id()));
        let board = root.join(BUNDLED);
        std::fs::create_dir_all(board.join("webview")).unwrap();
        std::fs::write(board.join(PAGE), "").unwrap();
        let found = find(Some(&root));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(found, Ok(board));
    }

    #[test]
    fn the_installer_carries_what_the_app_and_its_engine_look_for() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let bundled: Vec<&str> = config["bundle"]["resources"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(serde_json::Value::as_str)
            .collect();
        for wanted in [
            "board/webview/",
            "board/orchestra/",
            // Beside the engine's `dist` (`company/family.rs`): the backup of the git trees.
            "fleet/git-guard.mjs",
        ] {
            assert!(bundled.contains(&wanted), "{wanted} in {bundled:?}");
        }
    }
}
