//! Work that repeats is done by a worker of its own, in a new session every time.

use std::sync::Arc;

use super::{NO_CONDUCTOR, Service, lock};
use crate::wire::{ChatBody, Command, OrchestraState};

const GONE: &str = "Thợ của việc này đã bị xoá giữa chừng";
const SIGNED_OUT: &str = "Claude Code chưa đăng nhập";
const NO_REASON: &str = "Lượt chạy dừng vì lỗi";

impl Service {
    /// Gives `words` to the worker `name` of the project `owner`, which starts from nothing;
    /// `worker` is its id from an earlier time. Its id.
    ///
    /// # Errors
    /// The project cannot have one more, one of this name is there already, or it is at work.
    pub async fn give_fresh(
        self: &Arc<Self>,
        owner: &str,
        worker: Option<&str>,
        name: &str,
        words: String,
    ) -> Result<String, String> {
        let known = worker.filter(|id| self.orchestra(id).is_some());
        let id = if let Some(id) = known {
            id.to_owned()
        } else {
            self.add_worker(owner, name)?;
            let state = lock(&self.state);
            let mut below = state.conductors.iter();
            let made = below.rfind(|one| one.parent() == Some(owner) && one.name() == name);
            made.ok_or(NO_CONDUCTOR)?.id().to_owned()
        };
        self.with(&id, |conductor, _| conductor.fresh())?;
        let send = Command::Send {
            id: id.clone(),
            text: words,
            job_id: None,
        };
        self.run(send).await?;
        Ok(id)
    }

    /// Waits until the turn of `id` is over: its last words, or why it failed.
    ///
    /// # Errors
    /// It failed, or it is gone.
    pub async fn turn_over(&self, id: &str) -> Result<String, String> {
        let mut changes = self.changes();
        loop {
            changes.borrow_and_update();
            let one = self.orchestra(id).ok_or(GONE)?;
            match one.state {
                OrchestraState::Error => {
                    return Err(one.error.unwrap_or_else(|| NO_REASON.to_owned()));
                }
                OrchestraState::SignedOut => return Err(SIGNED_OUT.to_owned()),
                OrchestraState::Idle if !one.queued => {
                    let said = one.chat.into_iter().rev().find_map(|item| match item.body {
                        ChatBody::Text { text } => Some(text),
                        _ => None,
                    });
                    return Ok(said.unwrap_or_default());
                }
                _ => {}
            }
            changes.changed().await.map_err(|_| GONE)?;
        }
    }
}
