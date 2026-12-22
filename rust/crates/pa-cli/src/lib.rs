//! The board host as a library: `pixel-agents` (the CLI binary) and the
//! desktop app both run [`host::run`]. Until the final phase the host
//! launches the Node server (`node dist/cli.js`) as its child with every flag
//! passed through, supervises it and opens the RPC endpoint services will use.

mod args;
pub mod board;
mod child;
pub mod host;

pub use args::{HostArgs, OrchestraArgs};
