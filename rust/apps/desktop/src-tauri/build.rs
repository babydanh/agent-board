//! Tauri build script.

use std::path::Path;

/// `dist/cli.js` as `stage-resources.mjs` stages it (`resources::BUNDLED_CLI_JS`).
const STAGED_CLI_JS: &str = "gen/stage/board/node_modules/pixel-agents/dist/cli.js";

fn main() {
    // The bundled Node and board are staged into this gitignored folder by
    // `stage-resources.mjs` before `cargo tauri build`. tauri-build refuses a
    // missing resource path, so plain `cargo build`/`cargo test` (dev, CI)
    // get empty folders and the app falls back to PATH node + repo dist.
    for dir in ["gen/stage/node", "gen/stage/board"] {
        if let Err(error) = std::fs::create_dir_all(dir) {
            println!("cargo::warning=cannot create {dir}: {error}");
        }
    }
    // A release build has no dev fallback (resources.rs), so an unstaged one
    // fails here rather than on the user's machine.
    if std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none() {
        require_staged();
    }
    tauri_build::build();
}

fn require_staged() {
    let node = if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        "gen/stage/node/node.exe"
    } else {
        "gen/stage/node/node"
    };
    for file in [node, STAGED_CLI_JS] {
        println!("cargo::rerun-if-changed={file}");
        if !Path::new(file).is_file() {
            println!(
                "cargo::error={file} is missing: run `node rust/apps/desktop/stage-resources.mjs` before a release build"
            );
        }
    }
}
