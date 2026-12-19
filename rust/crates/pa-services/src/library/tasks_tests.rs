use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::tasks::Tasks;

/// Sets its flag when the future holding it is dropped (finished or aborted).
struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn pending(tasks: &Tasks, socket: &str, generation: u64) -> Arc<AtomicBool> {
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = DropFlag(Arc::clone(&dropped));
    tasks.spawn(socket.to_owned(), Some(generation), async move {
        let _guard = guard;
        std::future::pending::<()>().await;
    });
    dropped
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

#[tokio::test]
async fn close_socket_should_abort_only_the_tasks_of_that_socket() {
    let tasks = Tasks::default();
    let closed = pending(&tasks, "s1", 1);
    let other = pending(&tasks, "s2", 1);
    tasks.close_socket("s1");
    settle().await;
    assert!(closed.load(Ordering::SeqCst));
    assert!(!other.load(Ordering::SeqCst));
}

#[tokio::test]
async fn close_generation_should_abort_only_the_tasks_of_that_generation() {
    let tasks = Tasks::default();
    let old = pending(&tasks, "s1", 1);
    let current = pending(&tasks, "s1", 2);
    tasks.close_generation(1);
    settle().await;
    assert!(old.load(Ordering::SeqCst));
    assert!(!current.load(Ordering::SeqCst));
}

#[tokio::test]
async fn a_finished_task_should_leave_the_registry() {
    let tasks = Tasks::default();
    tasks.spawn("s1".to_owned(), Some(1), async {});
    settle().await;
    assert_eq!(tasks.len(), 0);
}

#[tokio::test]
async fn a_task_that_finishes_at_once_should_not_leave_an_entry_behind() {
    let tasks = Tasks::default();
    for _ in 0..50 {
        tasks.spawn("s1".to_owned(), Some(1), async {});
    }
    settle().await;
    assert_eq!(tasks.len(), 0);
}

fn spawn_flagged(tasks: &Tasks, generation: Option<u64>) -> (bool, Arc<AtomicBool>) {
    let ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran);
    let spawned = tasks.spawn("s1".to_owned(), generation, async move {
        flag.store(true, Ordering::SeqCst);
    });
    (spawned, ran)
}

#[tokio::test]
async fn spawn_should_refuse_a_generation_that_has_closed_and_run_nothing() {
    let tasks = Tasks::default();
    tasks.close_generation(3);
    let (spawned, ran) = spawn_flagged(&tasks, Some(3));
    settle().await;
    assert_eq!(
        (spawned, ran.load(Ordering::SeqCst), tasks.len()),
        (false, false, 0)
    );
}

#[tokio::test]
async fn spawn_should_refuse_a_peer_without_a_generation_and_run_nothing() {
    let tasks = Tasks::default();
    let (spawned, ran) = spawn_flagged(&tasks, None);
    settle().await;
    assert_eq!((spawned, ran.load(Ordering::SeqCst)), (false, false));
}

#[tokio::test]
async fn spawn_should_still_run_the_next_generation_after_one_closed() {
    let tasks = Tasks::default();
    tasks.close_generation(3);
    let (spawned, ran) = spawn_flagged(&tasks, Some(4));
    settle().await;
    assert_eq!((spawned, ran.load(Ordering::SeqCst)), (true, true));
}
