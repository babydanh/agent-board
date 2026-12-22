//! Tauri build script.

use std::path::Path;

/// What `npm run build:webview` writes, bundled as `page/`.
const PAGE: &str = "../../../../dist/orchestra";

fn main() {
    println!("cargo::rerun-if-changed={PAGE}");
    // tauri-build refuses a missing resource path: a plain `cargo test` gets an empty folder. An
    // installer without the page would open nothing, so a release build fails here.
    if let Err(error) = std::fs::create_dir_all(PAGE) {
        println!("cargo::warning=cannot create {PAGE}: {error}");
    }
    let release = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none();
    if release && !Path::new(PAGE).join("index.html").is_file() {
        println!("cargo::error={PAGE} is empty: run `npm run build:webview` first");
    }
    tauri_build::build();
}
