//! The company core under `--engine rust` (task 3.10 b): the ported
//! services in process and the client command dispatcher.

pub mod boot;
pub mod broker;
pub mod claude_log;
pub mod config;
pub mod coordinator;
pub mod core;
pub mod dispatch;
pub mod error;
pub mod family;
pub mod fields;
pub mod files;
pub mod folder;
pub mod inflight;
pub mod ledger;
pub mod omp;
pub mod os_fs;
pub mod ownership;
pub mod p2;
pub mod registry;
pub mod services;
pub mod turns;
pub mod work;
