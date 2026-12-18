//! Versioned replica state a service mirrors into Node (design §5.2).

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::Hub;
use crate::peer::lock;

/// Method and notification name of a service's replica, after `<service>.`.
pub const REPLICA_METHOD: &str = "$replica";

/// The whole replica state of one service plus a version that grows with
/// every publish. Notifications (`<service>.$replica`) and snapshots (the
/// `$replica` method) both carry `{version, state}`, so Node can drop a
/// snapshot reply that is older than a notification it already applied.
pub struct Replica {
    hub: Hub,
    method: String,
    current: Mutex<(u64, Value)>,
}

impl Replica {
    /// Starts at version 0 with `initial`.
    #[must_use]
    pub fn new(hub: &Hub, service: &str, initial: Value) -> Self {
        Self {
            hub: hub.clone(),
            method: format!("{service}.{REPLICA_METHOD}"),
            current: Mutex::new((0, initial)),
        }
    }

    /// Replaces the state and notifies the peer. The version bump and the
    /// notification happen under one lock, so versions reach the wire in order.
    pub fn publish(&self, state: Value) {
        let mut current = lock(&self.current);
        current.0 += 1;
        current.1 = state;
        self.hub.notify(&self.method, &wire(current.0, &current.1));
    }

    /// The `$replica` reply: the latest state and its version.
    #[must_use]
    pub fn snapshot(&self) -> Value {
        let current = lock(&self.current);
        wire(current.0, &current.1)
    }
}

impl std::fmt::Debug for Replica {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Replica")
            .field("method", &self.method)
            .field("version", &lock(&self.current).0)
            .finish_non_exhaustive()
    }
}

fn wire(version: u64, state: &Value) -> Value {
    json!({ "version": version, "state": state })
}
