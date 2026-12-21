//! One socket's commands that must reach their target in the order they were sent (Node's
//! event loop keeps a socket's terminal keystrokes in order; one task per command would not).
//!
//! Scope: one queue per socket of the front door, created by its first ordered command and
//! dropped when the socket closes; the jobs of one socket run one at a time.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};

use tokio::sync::mpsc;

/// One queued command.
pub type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

/// The ordered queues of a front door's sockets.
#[derive(Default)]
pub struct PerSocket(Mutex<HashMap<String, mpsc::UnboundedSender<Job>>>);

impl std::fmt::Debug for PerSocket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PerSocket").finish_non_exhaustive()
    }
}

impl PerSocket {
    /// Runs `job` after every job `socket_id` queued before it.
    pub fn push(&self, socket_id: &str, job: Job) {
        let mut queues = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let sender = queues.entry(socket_id.to_owned()).or_insert_with(|| {
            let (sender, mut jobs) = mpsc::unbounded_channel::<Job>();
            tokio::spawn(async move {
                while let Some(job) = jobs.recv().await {
                    job.await;
                }
            });
            sender
        });
        let _ = sender.send(job);
    }

    /// The socket closed: its queue ends once the jobs already queued ran.
    pub fn close(&self, socket_id: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(socket_id);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    /// TC-TERM-ORDER-01: one socket's jobs finish in the order they were queued even when an
    /// earlier one is slower; another socket's jobs do not wait for them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_sockets_jobs_run_in_order() {
        let queues = PerSocket::default();
        let done: Arc<Mutex<Vec<String>>> = Arc::default();
        for i in 0..20_u64 {
            let done = Arc::clone(&done);
            queues.push(
                "a",
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_millis(20 - i)).await;
                    done.lock().expect("done").push(format!("a{i}"));
                }),
            );
        }
        let other = Arc::clone(&done);
        queues.push(
            "b",
            Box::pin(async move {
                other.lock().expect("done").push("b".to_owned());
            }),
        );
        tokio::time::sleep(Duration::from_millis(600)).await;
        let done = done.lock().expect("done").clone();
        let a: Vec<String> = done
            .iter()
            .filter(|d| d.starts_with('a'))
            .cloned()
            .collect();
        let expected: Vec<String> = (0..20).map(|i| format!("a{i}")).collect();
        assert_eq!(a, expected);
        assert_eq!(
            done.first().map(String::as_str),
            Some("b"),
            "b waits for nobody"
        );
        queues.close("a");
        queues.close("b");
    }
}
