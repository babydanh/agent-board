//! Tauri build script.

use std::path::Path;

/// What `npm run build:webview` writes, bundled as `board/`: the canvas, and the page of a shared link.
const PAGES: [(&str, &str); 2] = [
    ("../../../../dist/webview", "canvas.html"),
    ("../../../../dist/orchestra", "index.html"),
];

fn main() {
    let release = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none();
    for (folder, page) in PAGES {
        println!("cargo::rerun-if-changed={folder}");
        // tauri-build refuses a missing resource path: a plain `cargo test` gets an empty folder. An
        // installer without the page would open nothing, so a release build fails here.
        if let Err(error) = std::fs::create_dir_all(folder) {
            println!("cargo::warning=cannot create {folder}: {error}");
        }
        if release && !Path::new(folder).join(page).is_file() {
            println!("cargo::error={folder} has no {page}: run `npm run build:webview` first");
        }
    }
    tauri_build::build();
}
