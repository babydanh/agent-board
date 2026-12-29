//! Orchestra: named conductors, each a Claude Code conversation bound to one project folder, whose
//! subagents show as jobs. Design: `openspec/changes/orchestra-app/design.md`.
//!
//! [`conductor`] is the pure state machine; [`service`] runs its effects, keeps the state on disk
//! and tells the clients.

mod accounts;
mod choice;
pub mod conductor;
pub mod contract;
mod copies;
mod defaults;
mod desk;
mod git;
mod habit;
mod job;
pub mod lavish;
mod lines;
mod load;
mod omp;
pub mod permission;
mod plan;
mod process;
mod prompt;
mod question;
pub mod redact;
pub mod screen;
pub mod service;
mod steps;
pub mod store;
pub mod wire;

pub mod tools;
pub mod trace;
pub use conductor::{RemoteUpdate, ask_notes_at_end};

/// The list and size of what the `git merge` in `command` would bring into `folder`.
#[must_use]
pub fn merge_size(folder: &std::path::Path, command: &str) -> Option<String> {
    git::coming_in(folder, &permission::merged(command)?)
}
pub use git::{NO_WORK, repository};
pub use job::{Child, Made};
pub use process::{NARROW_FLAGS, guard_settings, is_parents_variable};
