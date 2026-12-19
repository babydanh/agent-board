//! Ported board services exposed to the Node server over `pa-rpc`.
//!
//! Each service has a name that is both its RPC prefix (`<name>.<method>`)
//! and its token in `PIXEL_AGENTS_RUST_SERVICES`; the host registers only the
//! listed ones, and Node swaps in a stub for exactly those
//! (`server/src/rust/services.ts`).

pub mod folder_picker;
pub mod herdr;
pub mod usage;
pub mod voice;

use std::sync::Arc;

/// Comma-separated names of the services Rust serves (default: none).
pub const RUST_SERVICES_ENV: &str = "PIXEL_AGENTS_RUST_SERVICES";

/// Whether `name` is in a `PIXEL_AGENTS_RUST_SERVICES` list. Items are
/// trimmed and compared case-insensitively, as `parseRustServices` does.
#[must_use]
pub fn is_listed(list: &str, name: &str) -> bool {
    list.split(',')
        .any(|item| item.trim().eq_ignore_ascii_case(name))
}

/// Where the services reach outside services; production uses the defaults.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Groq's transcription endpoint (a fake on loopback in tests).
    pub groq_url: String,
    /// Where the herdr link reaches herdr, git and the omp files.
    pub herdr: herdr::HerdrSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            groq_url: voice::GROQ_TRANSCRIBE_URL.to_owned(),
            herdr: herdr::HerdrSettings::default(),
        }
    }
}

/// Adds every ported service named in `list` to `registry`. Names this crate
/// does not serve are ignored: Node keeps its own implementation for them.
#[must_use]
pub fn register(registry: pa_rpc::Registry, list: &str) -> pa_rpc::Registry {
    register_with(registry, list, &Settings::default())
}

/// [`register`] with explicit [`Settings`].
#[must_use]
pub fn register_with(
    mut registry: pa_rpc::Registry,
    list: &str,
    settings: &Settings,
) -> pa_rpc::Registry {
    // Taken before `with` consumes the registry: the usage reads call back into Node through it.
    let hub = registry.hub();
    if is_listed(list, folder_picker::NAME) {
        registry = registry.with(
            folder_picker::NAME,
            Arc::new(folder_picker::FolderPicker::new()),
        );
    }
    if is_listed(list, herdr::NAME) {
        registry = registry.with(
            herdr::NAME,
            Arc::new(herdr::Herdr::new(hub.clone(), &settings.herdr)),
        );
    }
    if is_listed(list, usage::NAME) {
        registry = registry.with(usage::NAME, Arc::new(usage::Usage::new(hub)));
    }
    if is_listed(list, voice::NAME) {
        registry = registry.with(
            voice::NAME,
            Arc::new(voice::Voice::with_groq_url(&settings.groq_url)),
        );
    }
    registry
}

#[cfg(test)]
mod tests {
    use super::is_listed;

    #[test]
    fn is_listed_should_match_case_insensitively() {
        assert!(is_listed("voice, FolderPicker", "folderPicker"));
    }

    #[test]
    fn is_listed_should_ignore_a_partial_name() {
        assert!(!is_listed("folderPickerX,folder", "folderPicker"));
    }

    #[test]
    fn is_listed_should_be_false_for_an_empty_list() {
        assert!(!is_listed("", "folderPicker"));
    }
}
