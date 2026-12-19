//! OS adapters: processes, PTY, pipes, git, read-only SQLite, Windows specifics.

#[cfg(windows)]
mod conpty;
#[cfg(windows)]
pub mod job;
pub mod pipe;
pub mod pty;
pub mod term_mirror;
