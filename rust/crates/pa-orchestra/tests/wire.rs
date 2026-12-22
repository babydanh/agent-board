//! The wire types against the shared samples.
#![allow(clippy::unwrap_used)]

use pa_orchestra::wire::{ClientMessage, ServerMessage};
use serde_json::Value;

const CLIENT: &str = include_str!("../../../../contract/orchestra/client-messages.json");
const SERVER: &str = include_str!("../../../../contract/orchestra/server-messages.json");

#[test]
fn client_messages_round_trip() {
    let typed: Vec<ClientMessage> = serde_json::from_str(CLIENT).unwrap();
    assert_eq!(
        serde_json::to_value(typed).unwrap(),
        serde_json::from_str::<Value>(CLIENT).unwrap()
    );
}

#[test]
fn server_messages_round_trip() {
    let typed: Vec<ServerMessage> = serde_json::from_str(SERVER).unwrap();
    assert_eq!(
        serde_json::to_value(typed).unwrap(),
        serde_json::from_str::<Value>(SERVER).unwrap()
    );
}
