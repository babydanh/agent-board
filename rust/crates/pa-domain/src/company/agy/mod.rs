//! Pure logic of the Antigravity (`agy`) runner (task 3.3, design 12b.4.3): argv, stream-json
//! parsing and the run state machine. Ports of `server/src/company/agyCode/*`; no IO here.

pub mod cli;
pub mod run;

#[cfg(test)]
mod cli_tests;
#[cfg(test)]
mod run_tests;
