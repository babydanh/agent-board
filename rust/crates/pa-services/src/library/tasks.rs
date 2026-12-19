//! The requests in flight: one task per request, owned by the socket that asked and by the Node
//! generation it came from (design §12b.2 kind F).

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::task::AbortHandle;

struct Entry {
    socket: String,
    generation: u64,
    handle: AbortHandle,
}

#[derive(Default)]
struct Registry {
    next: u64,
    running: HashMap<u64, Entry>,
    /// Generations whose Node child ended: a frame of theirs read late starts nothing.
    closed: BTreeSet<u64>,
}

/// The running request tasks.
#[derive(Clone, Default)]
pub(crate) struct Tasks {
    registry: Arc<Mutex<Registry>>,
}

impl std::fmt::Debug for Tasks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tasks")
            .field("running", &self.len())
            .finish()
    }
}

fn lock(registry: &Mutex<Registry>) -> MutexGuard<'_, Registry> {
    registry.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tasks {
    /// Runs `work` for `socket` of Node `generation` until it ends or its socket or generation
    /// closes. Refused (`false`, `work` dropped unrun) for a peer that announced no generation or
    /// for a generation that has closed.
    pub(crate) fn spawn(
        &self,
        socket: String,
        generation: Option<u64>,
        work: impl Future<Output = ()> + Send + 'static,
    ) -> bool {
        // The lock is held across the spawn: a task that ends at once waits for its entry to exist
        // before it removes it, so none is left behind; a concurrent close sees it or refuses it.
        let mut registry = lock(&self.registry);
        let Some(generation) = generation.filter(|value| !registry.closed.contains(value)) else {
            return false;
        };
        registry.next += 1;
        let id = registry.next;
        let tasks = Arc::clone(&self.registry);
        let handle = tokio::spawn(async move {
            work.await;
            lock(&tasks).running.remove(&id);
        })
        .abort_handle();
        registry.running.insert(
            id,
            Entry {
                socket,
                generation,
                handle,
            },
        );
        true
    }

    fn abort_where(&self, matches: impl Fn(&Entry) -> bool) {
        lock(&self.registry).running.retain(|_, entry| {
            let abort = matches(entry);
            if abort {
                entry.handle.abort();
            }
            !abort
        });
    }

    /// Aborts the requests of `socket` (it closed: nothing may be sent for it any more).
    pub(crate) fn close_socket(&self, socket: &str) {
        self.abort_where(|entry| entry.socket == socket);
    }

    /// Aborts the requests of Node `generation` (it ended; its sockets are gone).
    pub(crate) fn close_generation(&self, generation: u64) {
        lock(&self.registry).closed.insert(generation);
        self.abort_where(|entry| entry.generation == generation);
    }

    /// How many requests are running.
    pub(crate) fn len(&self) -> usize {
        lock(&self.registry).running.len()
    }
}
