//! A cap on the requests one privileged socket has running at once (3.10 b review P3).
//! Node runs every command on one event loop and has no such cap; the Rust board runs each
//! command as its own task, so a socket that floods requests could hold unbounded work.
//! A request past the cap gets its family's failure at once instead of running.
//!
//! Scope: one [`InFlight`] per board process; one permit pool per privileged socket,
//! dropped when the socket closes (requests still running keep their permits until done).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::egress::CompanyViewMode;
use crate::ingress::Outbound;

/// Requests one socket may have running; the board's own fan-outs stay far below it.
pub const MAX_IN_FLIGHT: usize = 128;

/// The permit pools of the open privileged sockets.
#[derive(Default)]
pub struct InFlight {
    sockets: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl std::fmt::Debug for InFlight {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InFlight").finish_non_exhaustive()
    }
}

/// A socket's sender that holds one permit until the request drops it.
struct Held {
    out: Arc<dyn Outbound>,
    _permit: OwnedSemaphorePermit,
}

impl Outbound for Held {
    fn reply(&self, message: Value) {
        self.out.reply(message);
    }

    fn reply_ref(&self, message: &Value) {
        self.out.reply_ref(message);
    }

    fn set_company_view(&self, mode: CompanyViewMode) {
        self.out.set_company_view(mode);
    }

    fn company_view(&self) -> CompanyViewMode {
        self.out.company_view()
    }

    // The socket's gate moves its egress lease on these; a wrapper that dropped them would
    // starve an attach of its frames and keep a detached socket on another viewer's session.
    fn terminal_attached(&self, session_id: &str, lease_id: &str) {
        self.out.terminal_attached(session_id, lease_id);
    }

    fn terminal_detached(&self, session_id: &str, lease_id: &str) {
        self.out.terminal_detached(session_id, lease_id);
    }
}

impl InFlight {
    /// The sender one request runs with, holding a permit while it lives; `None` when the
    /// socket already has [`MAX_IN_FLIGHT`] requests running.
    #[must_use]
    pub fn admit(&self, socket_id: &str, out: &Arc<dyn Outbound>) -> Option<Arc<dyn Outbound>> {
        let pool = Arc::clone(
            self.sockets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(socket_id.to_owned())
                .or_insert_with(|| Arc::new(Semaphore::new(MAX_IN_FLIGHT))),
        );
        let permit = pool.try_acquire_owned().ok()?;
        Some(Arc::new(Held {
            out: Arc::clone(out),
            _permit: permit,
        }))
    }

    /// The socket closed.
    pub fn forget(&self, socket_id: &str) {
        self.sockets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(socket_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sink;

    impl Outbound for Sink {
        fn reply(&self, _message: Value) {}
    }

    /// Counts the messages that came by reference and the ones copied for it.
    #[derive(Default)]
    struct Counted(Mutex<(usize, usize)>);

    impl Outbound for Counted {
        fn reply(&self, _message: Value) {
            self.0.lock().expect("counts").1 += 1;
        }

        fn reply_ref(&self, _message: &Value) {
            self.0.lock().expect("counts").0 += 1;
        }
    }

    /// TC-RAM-SERVER-01: a shared message passes the wrapper without a copy.
    #[test]
    fn a_held_sender_hands_a_shared_message_on_by_reference() {
        let counted = Arc::new(Counted::default());
        let out: Arc<dyn Outbound> = counted.clone();
        let held = InFlight::default()
            .admit("s1", &out)
            .expect("under the cap");
        held.reply_ref(&Value::Null);
        assert_eq!(*counted.0.lock().expect("counts"), (1, 0));
    }

    /// TC-INFLIGHT-01: a socket gets `MAX_IN_FLIGHT` running requests, the next is refused
    /// until one ends; another socket is not affected.
    #[test]
    fn a_socket_runs_at_most_the_cap_at_once() {
        let in_flight = InFlight::default();
        let out: Arc<dyn Outbound> = Arc::new(Sink);
        let mut held: Vec<_> = (0..MAX_IN_FLIGHT)
            .map(|_| in_flight.admit("s1", &out).expect("under the cap"))
            .collect();
        assert!(in_flight.admit("s1", &out).is_none(), "past the cap");
        assert!(in_flight.admit("s2", &out).is_some(), "another socket");
        held.pop();
        assert!(in_flight.admit("s1", &out).is_some(), "a request ended");
        in_flight.forget("s1");
        assert!(in_flight.sockets.lock().expect("map").get("s1").is_none());
    }
}
