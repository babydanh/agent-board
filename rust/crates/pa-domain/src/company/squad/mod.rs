//! Domain logic of the squad (task 3.8): the pure parts of Node's squad leader, ported for the
//! Rust service in `pa-services` (`server/src/company/squad/squadModel.ts`, the team of
//! `squadWiring.ts` and `core/src/squadCompleteness.ts`). No I/O here.

pub mod completeness;
pub mod leader;
pub mod members;
pub mod model;
pub mod prompt;

#[cfg(test)]
mod parity_tests;
