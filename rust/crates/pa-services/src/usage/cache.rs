//! `ReadCache` of `usagePage.ts`: one cached value per key, plus at most one
//! in-flight read per key. Two windows per slot: a non-forced request accepts
//! an entry younger than the TTL; a forced one accepts an entry younger than
//! the minimum interval, so a refresh control cannot start a process on every
//! click. Concurrent requests for a key share one read whatever their force
//! flag. Failed reads are never cached.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use tokio::sync::OnceCell;

use super::clock::Clock;
use super::error::UsageError;

/// `CacheWindows`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Windows {
    pub(crate) ttl_ms: i64,
    pub(crate) force_min_interval_ms: i64,
}

type Slot = Arc<OnceCell<Result<Value, UsageError>>>;

#[derive(Default)]
struct State {
    entries: HashMap<String, (Value, i64)>,
    inflight: HashMap<String, Slot>,
}

pub(crate) struct ReadCache {
    windows: Windows,
    clock: Clock,
    state: Mutex<State>,
}

impl ReadCache {
    pub(crate) fn new(windows: Windows, clock: Clock) -> Self {
        Self {
            windows,
            clock,
            state: Mutex::new(State::default()),
        }
    }

    /// The value for `key` and whether it came from the cache.
    ///
    /// # Errors
    /// What `read` failed with, for every caller that shared the read.
    pub(crate) async fn get<F, Fut>(
        &self,
        key: &str,
        force: bool,
        read: F,
    ) -> Result<(Value, bool), UsageError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Value, UsageError>>,
    {
        let slot = match self.join_or_hit(key, force) {
            Joined::Hit(value) => return Ok((value, true)),
            Joined::Slot(slot) => slot,
        };
        // The first caller to reach the cell runs its read; the others wait for that one's result.
        let outcome = slot.get_or_init(read).await.clone();
        self.finish(key, &slot, &outcome);
        outcome.map(|value| (value, false))
    }

    /// Under the lock: an in-flight read to share, a fresh entry, or a new in-flight slot.
    fn join_or_hit(&self, key: &str, force: bool) -> Joined {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(running) = state.inflight.get(key) {
            return Joined::Slot(Arc::clone(running));
        }
        let max_age = if force {
            self.windows.force_min_interval_ms
        } else {
            self.windows.ttl_ms
        };
        if let Some((value, read_at)) = state.entries.get(key)
            && (self.clock)() - read_at < max_age
        {
            return Joined::Hit(value.clone());
        }
        let slot = Slot::default();
        state.inflight.insert(key.to_owned(), Arc::clone(&slot));
        Joined::Slot(slot)
    }

    /// Stores a good read and ends the in-flight slot; every sharer does it, the first one counts.
    fn finish(&self, key: &str, slot: &Slot, outcome: &Result<Value, UsageError>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state
            .inflight
            .get(key)
            .is_some_and(|open| Arc::ptr_eq(open, slot))
        {
            return;
        }
        state.inflight.remove(key);
        if let Ok(value) = outcome {
            state
                .entries
                .insert(key.to_owned(), (value.clone(), (self.clock)()));
        }
    }
}

enum Joined {
    Hit(Value),
    Slot(Slot),
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::time::Duration;

    use serde_json::json;

    use super::super::error::Code;
    use super::*;

    const WINDOWS: Windows = Windows {
        ttl_ms: 60_000,
        force_min_interval_ms: 10_000,
    };

    fn cache() -> (ReadCache, Arc<AtomicI64>) {
        let now = Arc::new(AtomicI64::new(1_000_000));
        let clock_now = Arc::clone(&now);
        let clock: Clock = Arc::new(move || clock_now.load(Ordering::SeqCst));
        (ReadCache::new(WINDOWS, clock), now)
    }

    async fn counted(
        cache: &ReadCache,
        key: &str,
        force: bool,
        reads: &AtomicUsize,
    ) -> Result<(Value, bool), UsageError> {
        cache
            .get(key, force, || async {
                reads.fetch_add(1, Ordering::SeqCst);
                Ok(json!(reads.load(Ordering::SeqCst)))
            })
            .await
    }

    #[tokio::test]
    async fn get_should_read_on_a_miss() {
        let (cache, _) = cache();
        let reads = AtomicUsize::new(0);
        assert_eq!(
            counted(&cache, "k", false, &reads).await,
            Ok((json!(1), false))
        );
    }

    #[tokio::test]
    async fn get_should_serve_the_cache_inside_the_ttl() {
        let (cache, now) = cache();
        let reads = AtomicUsize::new(0);
        counted(&cache, "k", false, &reads).await.ok();
        now.fetch_add(59_999, Ordering::SeqCst);
        assert_eq!(
            counted(&cache, "k", false, &reads).await,
            Ok((json!(1), true))
        );
    }

    #[tokio::test]
    async fn get_should_read_again_after_the_ttl() {
        let (cache, now) = cache();
        let reads = AtomicUsize::new(0);
        counted(&cache, "k", false, &reads).await.ok();
        now.fetch_add(60_000, Ordering::SeqCst);
        assert_eq!(
            counted(&cache, "k", false, &reads).await,
            Ok((json!(2), false))
        );
    }

    #[tokio::test]
    async fn get_should_not_read_a_forced_request_inside_the_minimum_interval() {
        let (cache, now) = cache();
        let reads = AtomicUsize::new(0);
        counted(&cache, "k", false, &reads).await.ok();
        now.fetch_add(9_999, Ordering::SeqCst);
        assert_eq!(
            counted(&cache, "k", true, &reads).await,
            Ok((json!(1), true))
        );
    }

    #[tokio::test]
    async fn get_should_read_a_forced_request_sooner_than_the_ttl() {
        let (cache, now) = cache();
        let reads = AtomicUsize::new(0);
        counted(&cache, "k", false, &reads).await.ok();
        now.fetch_add(10_000, Ordering::SeqCst);
        assert_eq!(
            counted(&cache, "k", true, &reads).await,
            Ok((json!(2), false))
        );
    }

    #[tokio::test]
    async fn get_should_keep_keys_apart() {
        let (cache, _) = cache();
        let reads = AtomicUsize::new(0);
        counted(&cache, "a", false, &reads).await.ok();
        assert_eq!(
            counted(&cache, "b", false, &reads).await,
            Ok((json!(2), false))
        );
    }

    #[tokio::test]
    async fn get_should_not_cache_a_failed_read() {
        let (cache, _) = cache();
        let failure = UsageError::plain(Code::ReadFailed, "boom");
        let first = cache
            .get("k", false, || async { Err(failure.clone()) })
            .await;
        let reads = AtomicUsize::new(0);
        assert_eq!(
            (first, counted(&cache, "k", false, &reads).await),
            (Err(failure), Ok((json!(1), false)))
        );
    }

    #[tokio::test]
    async fn get_should_share_one_read_between_concurrent_requests() {
        let (cache, _) = cache();
        let reads = AtomicUsize::new(0);
        let slow = || async {
            reads.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(50)).await;
            Ok(json!("v"))
        };
        let (first, second) = tokio::join!(cache.get("k", false, slow), cache.get("k", true, slow));
        assert_eq!(
            (first, second, reads.load(Ordering::SeqCst)),
            (Ok((json!("v"), false)), Ok((json!("v"), false)), 1)
        );
    }

    #[tokio::test]
    async fn get_should_hand_a_shared_failure_to_every_waiter() {
        let (cache, _) = cache();
        let failure = UsageError::plain(Code::ReadFailed, "boom");
        let slow = || async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            Err(failure.clone())
        };
        let (first, second) =
            tokio::join!(cache.get("k", false, slow), cache.get("k", false, slow));
        assert_eq!((first, second), (Err(failure.clone()), Err(failure)));
    }
}
