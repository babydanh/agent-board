//! OS adapters: processes, PTY, pipes, git, read-only SQLite, Windows specifics.

#[cfg(windows)]
pub mod job;
