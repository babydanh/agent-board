//! The folder's state on its way over the pipe. It can be megabytes, mostly finished items that
//! do not change: an unchanged state is not sent again, and an unchanged `archived` list is left
//! out (the reader keeps the one it has).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::Value;

type Send_ = dyn Fn(Value) + Send + Sync;

/// Hashes of what the reader holds: the whole state, and its `archived` list.
#[derive(Default)]
struct Held {
    whole: u64,
    archived: u64,
}

pub(super) struct Publisher {
    held: Mutex<Held>,
    send: Box<Send_>,
}

fn hash(value: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.to_string().hash(&mut hasher);
    hasher.finish()
}

impl Publisher {
    pub(super) fn new(send: impl Fn(Value) + Send + Sync + 'static) -> Self {
        Self {
            held: Mutex::default(),
            send: Box::new(send),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The reader lost what it held (a new pipe): the next state goes whole.
    pub(super) fn forget(&self) {
        *self.held() = Held::default();
    }

    /// Sends what of `state` the reader does not hold yet.
    pub(super) fn publish(&self, mut state: Value) {
        let version = state.as_object_mut().and_then(|map| map.remove("version"));
        let whole = hash(&state);
        // Held while sending, so states leave in the order they were published.
        let mut held = self.held();
        if whole == held.whole {
            return;
        }
        let archived = state.get("archived").map_or(0, hash);
        if let Some(map) = state.as_object_mut() {
            if archived == held.archived {
                map.remove("archived");
            }
            if let Some(version) = version {
                map.insert("version".to_owned(), version);
            }
        }
        *held = Held { whole, archived };
        (self.send)(state);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;

    fn rig() -> (Publisher, Arc<Mutex<Vec<Value>>>) {
        let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
        let into = Arc::clone(&sent);
        (
            Publisher::new(move |value| into.lock().unwrap().push(value)),
            sent,
        )
    }

    fn state(version: u64, items: u32, archived: u32) -> Value {
        json!({ "version": version, "message": items, "archived": [archived] })
    }

    /// TC-IO-04: two refreshes that change nothing put nothing on the pipe.
    #[test]
    fn an_unchanged_state_should_not_be_sent_again() {
        let (publisher, sent) = rig();
        publisher.publish(state(1, 1, 1));
        publisher.publish(state(2, 1, 1));
        assert_eq!(sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn an_unchanged_archive_should_be_left_out() {
        let (publisher, sent) = rig();
        publisher.publish(state(1, 1, 1));
        publisher.publish(state(2, 2, 1));
        publisher.publish(state(3, 2, 2));
        let sent = sent.lock().unwrap();
        assert_eq!(sent[1], json!({ "version": 2, "message": 2 }));
        assert_eq!(sent[2]["archived"], json!([2]));
    }

    #[test]
    fn a_reader_that_starts_over_should_get_the_whole_state() {
        let (publisher, sent) = rig();
        publisher.publish(state(1, 1, 1));
        publisher.forget();
        publisher.publish(state(2, 1, 1));
        assert_eq!(sent.lock().unwrap()[1]["archived"], json!([1]));
    }
}
