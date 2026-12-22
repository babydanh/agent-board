//! Where the built page is: bundled in an installed app; in a debug build, also the repository's
//! `dist/orchestra`.

use std::path::{Path, PathBuf};

/// The page inside the resource folder (`tauri.conf.json`).
const BUNDLED: &str = "page";
/// The build machine's path, so a release build never uses it.
#[cfg(debug_assertions)]
const REPOSITORY: Option<&str> = Some(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../../dist/orchestra"
));
#[cfg(not(debug_assertions))]
const REPOSITORY: Option<&str> = None;

/// The folder that holds the page's `index.html`.
pub fn find(resources: Option<&Path>) -> Result<PathBuf, String> {
    let bundled = resources.map(|dir| dir.join(BUNDLED));
    [bundled, REPOSITORY.map(PathBuf::from)]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("index.html").is_file())
        .ok_or_else(|| "Bản cài này thiếu giao diện. Hãy cài lại app.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_page_comes_first() {
        let root = std::env::temp_dir().join(format!("orchestra-page-{}", std::process::id()));
        let page = root.join(BUNDLED);
        std::fs::create_dir_all(&page).unwrap();
        std::fs::write(page.join("index.html"), "").unwrap();
        let found = find(Some(&root));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(found, Ok(page));
    }
}
