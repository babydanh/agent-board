//! The company domain of P3 (design §12b): every module a P3 slice ports is
//! declared here once (task 3.0b), so slice lanes fill their own file and
//! never edit this one.

pub mod agy;
pub mod claude;
pub mod contract;
pub mod engine;
pub mod leader;
pub mod native_launch;
pub mod policy;
pub mod pool;
pub mod session_files;
pub mod session_log;
pub mod squad;
pub mod state;
pub mod store;
pub mod terminal_plane;
pub mod transcript;
pub mod verification;
pub mod work_items;
