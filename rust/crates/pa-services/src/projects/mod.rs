//! The `projects` slice (task 3.6, design §12b.4.7): the Project tree and its commands.
//! Rust owns projects.json and project-settings.json, reads the tree (activity.db, git, herdr)
//! and answers the `project*` family (`service.rs`); Node keeps the sockets, the privilege
//! decision and the company, which this side reaches through reverse calls (`ports.rs`).
//! The engine (store, tree caches, transcript facts, settings) is one per host process.

mod commands;
mod comments;
mod compare;
mod config;
mod diff;
mod engine;
mod error;
mod image;
mod merge;
mod patch;
mod paths;
mod ports;
mod progress;
mod reads;
mod replies;
mod requests;
mod runner;
mod service;
mod session_link;
mod session_start;
mod session_stop;
mod session_wake;
mod settings;
mod slug;
mod source;
mod squad;
mod stopped;
mod store;
mod text;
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

use std::sync::Arc;

use pa_rpc::Registry;

use self::engine::{EngineDeps, ProjectsEngine};
use crate::fleet::Fleet;
use crate::herdr::Herdr;
use crate::ledger::Ledger;
use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "projects";

/// Adds this slice's service to `registry` (the one registration path). It reaches herdr, the
/// ledger and the cloud control through the slices registered before it (its Requires).
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let deps = EngineDeps {
        herdr: handles.get::<Herdr>(crate::herdr::NAME),
        ledger: handles.get::<Ledger>(crate::ledger::NAME),
        fleet: handles.get::<Fleet>(crate::fleet::NAME),
    };
    let home = std::env::home_dir().unwrap_or_default();
    let projects = Arc::new(service::Projects::new(
        registry.hub(),
        ProjectsEngine::new(&home, deps),
    ));
    let shared = projects.shared();
    handles.on_generation_closed(Box::new(move |generation| {
        shared.close_generation(generation);
        Box::pin(async {})
    }));
    registry.with(NAME, projects)
}
