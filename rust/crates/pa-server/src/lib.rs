//! The axum front door of the board (task 3.10): HTTP and WebSocket routes,
//! the privilege tiers of design §6b, the egress gate, discovery files, and
//! the `--engine rust` board run. Part (a) only: the company core, the
//! dispatcher and the remaining routes come in parts (b) and (c).

pub mod args;
pub mod auth;
pub mod company;
pub mod discovery;
pub mod egress;
pub mod engine;
mod front_door;
pub mod ingress;

pub use front_door::{FrontDoor, FrontDoorConfig, Hub, MAX_WS_MESSAGE_BYTES};
