//! Tauri build script.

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
    tauri_build::build();
}
