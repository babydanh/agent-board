//! Pure logic of the Claude Code runners (task 3.3, design 12b.4.3): argv, stream-json and turn
//! output parsing, the auth reading, the MCP config filter and the run state machine. Ports of
//! `server/src/company/claudeCode/*`; no IO here, the service in `pa-services` spawns the processes.

pub mod cli;
pub mod mcp;
pub mod run;
pub mod stream;

#[cfg(test)]
mod cli_tests;
#[cfg(test)]
mod mcp_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod stream_tests;
