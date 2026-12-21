//! The company core under `--engine rust` (task 3.10 b): the ported
//! services in process and the client command dispatcher.

pub mod answers;
pub mod boot;
pub mod briefs;
pub mod broker;
pub mod chat;
pub mod claude_log;
pub mod config;
pub mod coordinator;
pub mod core;
pub mod dispatch;
pub mod draft;
pub mod drain;
pub mod error;
pub mod family;
pub mod fields;
pub mod files;
pub mod folder;
pub mod follower;
pub mod gateway;
pub mod handoff;
pub mod host;
pub mod inflight;
pub mod ledger;
pub mod local;
pub mod log_actor;
pub mod omp;
pub mod os_fs;
pub mod ownership;
pub mod p2;
pub mod per_socket;
pub mod proc;
pub mod registry;
pub mod results;
pub mod review;
pub mod route;
pub mod runs;
pub mod scheduler;
pub mod services;
pub mod term;
pub mod turns;
pub mod work;

// The rest of the company runtime (task 3.10): what runs report on their own.
pub mod insight;
pub mod live;
pub mod rpc;
pub mod sweep;
pub mod verify_discovery;

// The verification chain under --engine rust (company_verify, company_report).
pub mod prerequisite;
pub mod report;
pub mod verify;
pub mod verify_proc;
