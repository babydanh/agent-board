//! `once` of `rust/workItems.ts:223-266`: a reverse call the slices send again with the same key
//! after a pipe drop joins the first run and gets its answer, instead of running twice.
//!
//! Locking: one mutex over the answers; never held across an await. The first run is a spawned
//! task, so a caller that goes away does not stop it (Node's promise runs on).
//!
//! Scope: one per [`crate::company::work::Work`] (Node keeps one map per folder; keys here carry
//! the folder's namespace directory).

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pa_rpc::RpcError;
use serde_json::Value;
use tokio::sync::watch;

/// What a reverse call answered: its value, or its error code and message.
pub type Stored = Result<Value, (Option<String>, String)>;

/// `ANSWER_TTL_MS`: kept this long when the call names no `keepMs`.
const TTL: Duration = Duration::from_mins(10);
/// `ANSWER_KEEP_MAX_MS`: the longest `keepMs` honoured.
const KEEP_MAX: Duration = Duration::from_hours(7);
/// `ANSWER_KEEP_MARGIN_MS`: added to `keepMs`, and kept past the settle.
const MARGIN: Duration = Duration::from_mins(1);
/// `ANSWER_MEMORY_MAX`.
const MEMORY_MAX: usize = 256;

struct Entry {
    answer: watch::Receiver<Option<Stored>>,
    keep_until: Instant,
}

impl Entry {
    fn settled(&self) -> bool {
        self.answer.borrow().is_some()
    }
}

type Map = HashMap<String, Entry>;

/// The answers kept by key.
#[derive(Default)]
pub struct Answers {
    map: Arc<Mutex<Map>>,
}

impl std::fmt::Debug for Answers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answers").finish_non_exhaustive()
    }
}

fn lock(map: &Mutex<Map>) -> MutexGuard<'_, Map> {
    map.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `keepMs` as a duration: its own (non-negative) or the default, capped, plus the margin.
fn keep_of(keep_ms: &Value) -> Duration {
    let wanted = keep_ms
        .as_f64()
        .filter(|ms| *ms >= 0.0 && ms.is_finite())
        .map_or(TTL, |ms| {
            Duration::from_secs_f64(ms / 1000.0).min(KEEP_MAX + MARGIN)
        });
    wanted.min(KEEP_MAX) + MARGIN
}

/// `forgetAnswers`: settled answers past their keep go; past the ceiling the oldest settled go.
fn forget(map: &mut Map, now: Instant) {
    map.retain(|_, entry| !entry.settled() || now <= entry.keep_until);
    if map.len() <= MEMORY_MAX {
        return;
    }
    let mut settled: Vec<(String, Instant)> = map
        .iter()
        .filter(|(_, entry)| entry.settled())
        .map(|(key, entry)| (key.clone(), entry.keep_until))
        .collect();
    settled.sort_by_key(|(_, keep_until)| *keep_until);
    for (key, _) in settled {
        if map.len() <= MEMORY_MAX {
            return;
        }
        map.remove(&key);
    }
}

impl Answers {
    /// Runs `run` once per key; a call with the same key while it runs or within its keep gets
    /// the same answer. No key: it just runs.
    ///
    /// # Errors
    /// The run's error, as a service error with its code.
    pub async fn once<F>(
        &self,
        key: Option<&str>,
        keep_ms: &Value,
        run: F,
    ) -> Result<Value, RpcError>
    where
        F: Future<Output = Stored> + Send + 'static,
    {
        let Some(key) = key else {
            return answer_of(run.await);
        };
        let mut answer = self.join(key, keep_of(keep_ms), run);
        let stored = match answer.wait_for(Option::is_some).await {
            Ok(stored) => stored.clone(),
            Err(_) => None,
        };
        let stored =
            stored.unwrap_or_else(|| Err((None, "the call ended without an answer".to_owned())));
        answer_of(stored)
    }

    /// The answer of `key`, started with `run` when there is none.
    fn join<F>(&self, key: &str, keep: Duration, run: F) -> watch::Receiver<Option<Stored>>
    where
        F: Future<Output = Stored> + Send + 'static,
    {
        let now = Instant::now();
        let mut map = lock(&self.map);
        if let Some(known) = map.get_mut(key) {
            known.keep_until = known.keep_until.max(now + keep);
            return known.answer.clone();
        }
        let (tx, rx) = watch::channel(None);
        map.insert(
            key.to_owned(),
            Entry {
                answer: rx.clone(),
                keep_until: now + keep,
            },
        );
        forget(&mut map, now);
        let (answers, key) = (Arc::clone(&self.map), key.to_owned());
        tokio::spawn(async move {
            let stored = run.await;
            let mut map = lock(&answers);
            if let Some(entry) = map.get_mut(&key) {
                entry.keep_until = entry.keep_until.max(Instant::now() + MARGIN);
            }
            tx.send_replace(Some(stored));
        });
        rx
    }
}

fn answer_of(stored: Stored) -> Result<Value, RpcError> {
    stored.map_err(|(code, message)| RpcError::service("Error", code.as_deref(), message))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;

    use super::*;

    fn counted(
        runs: &Arc<AtomicUsize>,
        value: i64,
    ) -> impl Future<Output = Stored> + Send + 'static {
        let runs = Arc::clone(runs);
        async move {
            runs.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(50)).await;
            Ok(json!(value))
        }
    }

    // TC-WORK-ONCE-01 (rust/workItems.ts:223-266): a call sent again with its key, while the first
    // runs or after it answered, joins it; a call without a key always runs.
    #[tokio::test]
    async fn a_resent_key_joins_the_first_answer() {
        let answers = Answers::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let keep = Value::Null;
        let (a, b) = tokio::join!(
            answers.once(Some("d\u{0}k"), &keep, counted(&runs, 1)),
            answers.once(Some("d\u{0}k"), &keep, counted(&runs, 2)),
        );
        let later = answers
            .once(Some("d\u{0}k"), &keep, counted(&runs, 3))
            .await;
        assert_eq!(
            (a.ok(), b.ok(), later.ok()),
            (Some(json!(1)), Some(json!(1)), Some(json!(1)))
        );
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        let failed = answers
            .once(Some("d\u{0}e"), &keep, async {
                Err((Some("x_code".to_owned()), "nope".to_owned()))
            })
            .await;
        assert!(
            matches!(failed, Err(RpcError::Service { code: Some(ref c), .. }) if c == "x_code")
        );
        answers.once(None, &keep, counted(&runs, 4)).await.ok();
        answers.once(None, &keep, counted(&runs, 5)).await.ok();
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }
}
