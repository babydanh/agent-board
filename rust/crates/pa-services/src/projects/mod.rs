//! The `projects` slice: projects (task 3.6, design §12b.4.7).
//! Placeholder from task 3.0b: it serves nothing until its lane ports it, and
//! Node refuses the token with `rust_service_not_ported` until then.

// The read side of the slice (task 3.6): wired by projects::mod (task 3.6).
#[allow(dead_code)]
mod commands;
#[allow(dead_code)]
mod comments;
#[allow(dead_code)]
mod compare;
#[allow(dead_code)]
mod config;
#[allow(dead_code)]
mod diff;
#[allow(dead_code)]
mod engine;
#[allow(dead_code)]
mod error;
#[allow(dead_code)]
mod image;
#[allow(dead_code)]
mod merge;
#[allow(dead_code)]
mod patch;
#[allow(dead_code)]
mod paths;
#[allow(dead_code)]
mod ports;
#[allow(dead_code)]
mod progress;
#[allow(dead_code)]
mod reads;
#[allow(dead_code)]
mod replies;
#[allow(dead_code)]
mod requests;
#[allow(dead_code)]
mod runner;
#[allow(dead_code)]
mod session_link;
#[allow(dead_code)]
mod session_start;
#[allow(dead_code)]
mod session_stop;
#[allow(dead_code)]
mod session_wake;
#[allow(dead_code)]
mod settings;
#[allow(dead_code)]
mod slug;
#[allow(dead_code)]
mod source;
#[allow(dead_code)]
mod squad;
#[allow(dead_code)]
mod stopped;
#[allow(dead_code)]
mod store;
#[allow(dead_code)]
mod text;
#[allow(dead_code)]
mod tree;

#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod engine_fakes;
#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod git_fixture;
#[cfg(test)]
mod git_tests;
#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod session_tests;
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
