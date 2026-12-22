//! Domain logic of work items (task 3.7): the pure parts the Node `WorkItemService` uses, ported
//! for the Rust service in `pa-services`. No IO here beyond the `std::fs` agent and repo scans of
//! `catalog`; git runs as command plans the caller executes.

pub mod archive;
pub mod catalog;
pub mod cloud;
pub mod conflict;
pub mod delivery;
pub mod dispatch_prompt;
pub mod graph;
pub mod js;
pub mod judge;
pub mod model;
pub mod scheduler;
pub mod settings;
pub mod store;
pub mod text;
pub mod worktree;

#[cfg(test)]
mod archive_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod cloud_tests;
#[cfg(test)]
mod conflict_tests;
#[cfg(test)]
mod delivery_tests;
#[cfg(test)]
mod dispatch_prompt_tests;
#[cfg(test)]
mod graph_tests;
#[cfg(test)]
mod js_tests;
#[cfg(test)]
mod judge_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod scheduler_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod worktree_tests;
