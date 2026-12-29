//! OS adapters: processes, PTY, pipes, git, read-only SQLite, Windows specifics.

pub mod awake;
#[cfg(windows)]
mod conpty;
#[cfg(windows)]
pub mod job;
pub mod load;
pub mod omp_bridge;
pub mod pipe;
pub mod pty;
pub mod sqlite;
pub mod supervisor;
pub mod system;
pub mod term_mirror;
pub mod terminal;
pub mod tree;
