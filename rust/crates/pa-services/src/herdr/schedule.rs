//! The link's timers behind one seam, so tests drive time
//! (`HerdrScheduler` of `herdrLink.ts`).

use std::fmt;
use std::time::Duration;

/// What a timer runs; it runs once, synchronously, from the scheduler.
pub type Callback = Box<dyn FnOnce() + Send + 'static>;

/// Schedules callbacks. Production uses tokio timers; tests use a clock they fire.
pub trait Scheduler: Send + Sync + 'static {
    /// Runs `callback` after `delay` unless the returned [`Cancel`] runs first.
    fn schedule(&self, delay: Duration, callback: Callback) -> Cancel;
}

/// Cancels one scheduled callback. Dropping it leaves the callback scheduled.
pub struct Cancel(Option<Box<dyn FnOnce() + Send + 'static>>);

impl Cancel {
    /// A cancel that runs `cancel`.
    pub fn new(cancel: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(cancel)))
    }

    /// Cancels the callback; harmless once it ran.
    pub fn cancel(mut self) {
        if let Some(cancel) = self.0.take() {
            cancel();
        }
    }
}

impl fmt::Debug for Cancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cancel").finish_non_exhaustive()
    }
}

/// Tokio timers. Must be used inside a tokio runtime.
#[derive(Debug, Default)]
pub(crate) struct TokioScheduler;

impl Scheduler for TokioScheduler {
    fn schedule(&self, delay: Duration, callback: Callback) -> Cancel {
        let task = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            callback();
        });
        let abort = task.abort_handle();
        Cancel::new(move || abort.abort())
    }
}

/// Resolves once `delay` passed on `scheduler`; never cancelled, as `herdrLink.ts` waits.
pub(crate) async fn wait(scheduler: &dyn Scheduler, delay: Duration) {
    let (done, waited) = tokio::sync::oneshot::channel::<()>();
    let _pending = scheduler.schedule(
        delay,
        Box::new(move || {
            let _ = done.send(());
        }),
    );
    // A scheduler that drops the callback ends the wait too.
    let _ = waited.await;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::{Scheduler, TokioScheduler};

    #[tokio::test]
    async fn a_cancelled_timer_should_never_run() {
        let ran = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&ran);
        TokioScheduler
            .schedule(
                Duration::from_millis(10),
                Box::new(move || seen.store(true, Ordering::SeqCst)),
            )
            .cancel();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!ran.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn wait_should_resolve_after_the_delay() {
        tokio::time::timeout(
            Duration::from_secs(5),
            super::wait(&TokioScheduler, Duration::from_millis(10)),
        )
        .await
        .expect("the wait resolves");
    }
}
