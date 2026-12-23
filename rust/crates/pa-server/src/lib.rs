//! The axum front door of the board (task 3.10): HTTP and WebSocket routes,
//! the privilege tiers of design §6b, the egress gate, discovery files, and
//! the `--engine rust` board run. Part (a) only: the company core, the
//! dispatcher and the remaining routes come in parts (b) and (c).

pub mod agent_api;
pub mod args;
pub mod auth;
pub mod company;
pub mod discovery;
pub mod egress;
pub mod engine;
mod front_door;
pub mod ingress;
pub mod orchestra;
pub mod share;
pub mod surface;
pub mod terminals;
pub mod voice_routes;

pub use front_door::{
    BroadcastObserver, Extensions, FrontDoor, FrontDoorConfig, Hub, MAX_READ_ONLY_WS_SOCKETS,
    MAX_WS_MESSAGE_BYTES, MAX_WS_SOCKETS, ProofFiles,
};
