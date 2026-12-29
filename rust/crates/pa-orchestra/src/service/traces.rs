//! What the conductors ran, handed to the trace and read from it for the page.

use std::sync::Arc;

use super::{NO_CONDUCTOR, Service, State, lock, tree};
use crate::contract::Page;
use crate::contract::trace::{Line, List, Output};
use crate::trace::read::{self, After, Wanted};

const MAX_WORDS: usize = 200;
const LONG_WORDS: &str = "Gõ ngắn hơn 200 ký tự";
const BAD_PAGE: &str = "Không đọc tiếp được từ đây, mở lại vết";
const NOT_KEPT: &str = "Lệnh này chưa xong hoặc vết của nó đã cũ quá";

impl Service {
    /// Hands over what ended; it is written elsewhere.
    pub(super) fn keep_traces(&self, state: &mut State) {
        for conductor in &mut state.conductors {
            let ran = conductor.take_ran();
            self.trace.send(conductor.id(), ran);
        }
    }

    /// The calls of a conductor and all below it, or of everyone, the newest first.
    ///
    /// # Errors
    /// There is no such conductor, or the words or the page are no good.
    pub async fn trace_list(self: &Arc<Self>, wanted: List) -> Result<Page<Line>, String> {
        let words = wanted.words.unwrap_or_default().to_lowercase();
        if words.chars().count() > MAX_WORDS {
            return Err(LONG_WORDS.to_owned());
        }
        let after = wanted.after.as_deref().map(After::parse);
        let after = after.map(|after| after.ok_or(BAD_PAGE)).transpose()?;
        let wanted = Wanted {
            owners: self.owners(wanted.id.as_deref(), wanted.owner.as_deref())?,
            words: words.split_whitespace().map(str::to_owned).collect(),
            failed: wanted.failed,
            after,
        };
        self.trace.caught_up().await;
        let folder = self.trace.folder().to_owned();
        let page = tokio::task::spawn_blocking(move || read::list(&folder, wanted)).await;
        page.map_err(|error| error.to_string())
    }

    /// The whole output of a call.
    ///
    /// # Errors
    /// Its conductor is gone, it is not over, or it is no longer kept.
    pub async fn trace_read(self: &Arc<Self>, id: &str) -> Result<Output, String> {
        let (owner, key) = id.split_once(':').ok_or(NOT_KEPT)?;
        // The id of one that is there, so no path is made of what a page sent.
        let owner = self.owners(None, Some(owner))?.remove(0).0;
        let key = key.to_owned();
        self.trace.caught_up().await;
        let folder = self.trace.folder().to_owned();
        let found = tokio::task::spawn_blocking(move || read::output(&folder, &owner, &key)).await;
        let found = found.map_err(|error| error.to_string())?;
        found.ok_or_else(|| NOT_KEPT.to_owned())
    }

    /// Id and name of `owner` alone, else of `id` and those below it, else of all. Never empty when
    /// one was named.
    fn owners(
        &self,
        id: Option<&str>,
        owner: Option<&str>,
    ) -> Result<Vec<(String, String)>, String> {
        let state = lock(&self.state);
        let within = |one: &str| id.is_none_or(|id| one == id || tree::under(&state, one, id));
        let all = state
            .conductors
            .iter()
            .filter(|one| within(one.id()) && owner.is_none_or(|owner| one.id() == owner));
        let found: Vec<_> = all
            .map(|one| (one.id().to_owned(), one.name().to_owned()))
            .collect();
        if found.is_empty() && (id.is_some() || owner.is_some()) {
            return Err(NO_CONDUCTOR.to_owned());
        }
        Ok(found)
    }
}
