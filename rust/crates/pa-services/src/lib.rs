//! Ported board services exposed to the Node server over `pa-rpc`.
//!
//! Each service has a name that is both its RPC prefix (`<name>.<method>`)
//! and its token in `PIXEL_AGENTS_RUST_SERVICES`; the host registers only the
//! listed ones, and Node swaps in a stub for exactly those
//! (`server/src/rust/services.ts`).

pub mod folder_picker;

/// Comma-separated names of the services Rust serves (default: none).
pub const RUST_SERVICES_ENV: &str = "PIXEL_AGENTS_RUST_SERVICES";

/// Whether `name` is in a `PIXEL_AGENTS_RUST_SERVICES` list. Items are
/// trimmed and compared case-insensitively, as `parseRustServices` does.
#[must_use]
pub fn is_listed(list: &str, name: &str) -> bool {
    list.split(',')
        .any(|item| item.trim().eq_ignore_ascii_case(name))
}

/// Adds every ported service named in `list` to `registry`. Names this crate
/// does not serve are ignored: Node keeps its own implementation for them.
#[must_use]
pub fn register(registry: pa_rpc::Registry, list: &str) -> pa_rpc::Registry {
    if !is_listed(list, folder_picker::NAME) {
        return registry;
    }
    registry.with(
        folder_picker::NAME,
        std::sync::Arc::new(folder_picker::FolderPicker::new()),
    )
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
