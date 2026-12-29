//! What of a conductor the desk shows; see [`crate::desk`].

use serde::{Deserialize, Serialize};

use super::{ANSWERED, Conductor, Effect};
use crate::question;
use crate::wire::{Ask, ChatBody, ChatItem, Engine, OrchestraState, Plan};

/// Pages that wait for the user at once; the oldest goes for a new one.
const MAX_PAGES: usize = 20;
/// Starts what the app itself says in the user's place.
const BY_APP: &str = "(App)";

/// A page it named, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shown {
    pub(crate) named: crate::lavish::Named,
    pub(crate) at: i64,
}

/// Where in the talk it is; names are given out in order.
pub(crate) fn place(item: &ChatItem) -> u64 {
    item.id
        .get(1..)
        .and_then(|at| at.parse().ok())
        .unwrap_or_default()
}

impl Conductor {
    /// Its questions that wait, and those of its jobs, with the job.
    pub(crate) fn open_asks(&self) -> impl Iterator<Item = (&Ask, Option<&str>)> {
        let held = self.held.iter().map(|ask| (ask, None));
        let live = self.asks.iter();
        held.chain(live.map(|pending| (&pending.ask, pending.job.as_deref())))
    }

    /// Whether the user still has to answer something of it: it goes with its questions and pages.
    pub(crate) fn has_on_desk(&self) -> bool {
        !self.pages.is_empty() || self.open_asks().next().is_some()
    }

    /// The plan the user is to press; not one that starts by itself.
    pub(crate) fn plan_that_waits(&self) -> Option<&Plan> {
        self.consent
            .pending()
            .filter(|_| self.plan_to_press().is_none())
    }

    pub(crate) fn pages(&self) -> &[Shown] {
        &self.pages
    }

    /// A page named again takes the place of the one before.
    pub(super) fn show_pages(&mut self, named: Vec<crate::lavish::Named>, now: i64) {
        if named.is_empty() {
            return;
        }
        for named in named {
            self.pages.retain(|page| page.named.file != named.file);
            self.pages.push(Shown { named, at: now });
        }
        let excess = self.pages.len().saturating_sub(MAX_PAGES);
        self.pages.drain(..excess);
        self.changed();
    }

    /// The user said what they think of it.
    pub(crate) fn drop_page(&mut self, file: &str) {
        self.pages.retain(|page| page.named.file != file);
        self.changed();
    }

    pub(crate) fn rests(&self) -> bool {
        self.state() == OrchestraState::Idle
    }

    /// Its last words, when nobody spoke to it since.
    pub(crate) fn words_left(&self) -> Option<&ChatItem> {
        let spoken =
            |item: &&ChatItem| matches!(item.body, ChatBody::Text { .. } | ChatBody::User { .. });
        let last = self.chat.iter().rev().find(spoken)?;
        matches!(last.body, ChatBody::Text { .. }).then_some(last)
    }

    /// The place in its talk what is said next comes after.
    pub(crate) fn mark(&self) -> u64 {
        self.next
    }

    /// Work or a word about it from the one above; it stands in the talk as the user's words do.
    pub(super) fn say_given(&mut self, text: String, now: i64) {
        let first = self.chat.front().map_or(0, place);
        self.given.retain(|at| *at >= first);
        self.given.push(self.next);
        self.say(ChatBody::User { text }, now);
    }

    /// How often the user themselves spoke to it since `mark`.
    pub(crate) fn spoken_to_since(&self, mark: u64) -> usize {
        let after = self.chat.iter().rev();
        let after = after.take_while(|item| place(item) >= mark);
        let by_user = |item: &&ChatItem| matches!(&item.body, ChatBody::User { text } if !text.starts_with(BY_APP));
        let given = |item: &&ChatItem| self.given.contains(&place(item));
        after.filter(by_user).filter(|item| !given(item)).count()
    }

    /// The user asks about a question instead of answering it. A program that stands still for the
    /// answer reads no message, so `words` go to it as the answer; `text` is what the talk shows.
    ///
    /// # Errors
    /// The question is gone, or no message is taken now.
    pub(crate) fn ask_back(
        &mut self,
        ask: &str,
        words: &str,
        text: &str,
        now: i64,
    ) -> Result<Vec<Effect>, &'static str> {
        if let Some(at) = self.held.iter().position(|held| held.id == ask) {
            let effects = self.send(words, None, now)?;
            self.held.remove(at);
            self.changed();
            return Ok(effects);
        }
        let at = self.asks.iter().position(|pending| pending.ask.id == ask);
        let pending = at.and_then(|at| self.asks.remove(at)).ok_or(ANSWERED)?;
        let mut effects = self.write(if pending.request_id == super::screen::ON_SCREEN {
            crate::screen::instead(words)
        } else {
            question::deny(&pending.request_id, words)
        });
        if self.engine() == Engine::Omp {
            // omp tells its model only that the answer was no.
            effects.extend(self.tell(words, text, now));
        } else {
            let text = text.to_owned();
            self.say(ChatBody::User { text }, now);
        }
        self.settle_ask(pending.job.as_deref());
        Ok(effects)
    }
}
