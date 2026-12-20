//! The `projects` slice: projects (task 3.6, design §12b.4.7).
//! Placeholder from task 3.0b: it serves nothing until its lane ports it, and
//! Node refuses the token with `rust_service_not_ported` until then.

// The read side of the slice (task 3.6): wired by projects::mod (task 3.6).
#[allow(dead_code)]
mod config;
#[allow(dead_code)]
mod error;
#[allow(dead_code)]
mod paths;
#[allow(dead_code)]
mod progress;
#[allow(dead_code)]
mod reads;
#[allow(dead_code)]
mod stopped;
#[allow(dead_code)]
mod store;
#[allow(dead_code)]
mod text;
#[allow(dead_code)]
mod tree;

#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod stopped_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tree_tests;

use pa_rpc::Registry;

use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "projects";

/// Adds this slice's service to `registry` (the one registration path);
/// the placeholder adds nothing.
#[must_use]
pub fn register(registry: Registry, _handles: &mut SliceHandles) -> Registry {
    registry
}
