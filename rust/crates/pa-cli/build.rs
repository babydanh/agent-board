//! Embeds `pixel-agents.manifest` in the board's exe: it asks Windows (10 2004 and later; older
//! ones ignore it) for the segment heap, which gives freed memory back. The classic heap kept
//! hundreds of MB after the big ledger snapshots.

fn main() {
    println!("cargo:rerun-if-changed=pixel-agents.manifest");
    let target = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    // Only the MSVC linker knows these flags.
    if target != "msvc" {
        return;
    }
    for arg in [
        "/MANIFEST:EMBED".to_owned(),
        // No execution level is asked for, as before.
        "/MANIFESTUAC:NO".to_owned(),
        format!("/MANIFESTINPUT:{dir}\\pixel-agents.manifest"),
    ] {
        println!("cargo:rustc-link-arg-bin=pixel-agents={arg}");
    }
}
