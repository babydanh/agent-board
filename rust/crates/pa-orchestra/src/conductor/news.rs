//! What ended on other machines, until the conductor has been told: it wakes a sleeping one once,
//! with what came close together, and is kept over a restart.

use serde_json::json;

use super::{Conductor, Effect};

/// How long the first piece of news waits for more.
const GATHER_MS: i64 = 5_000;

#[derive(Debug, Default)]
pub(super) struct News {
    /// Not yet known to have reached the program.
    pub(super) waiting: Vec<String>,
    /// When the oldest one not yet written came.
    since: i64,
    /// How many of them were written, and wait for the program to say it has them.
    written: usize,
}

impl News {
    pub(super) fn kept(waiting: Vec<String>) -> Self {
        Self {
            waiting,
            ..Self::default()
        }
    }

    pub(super) fn add(&mut self, sentence: String, now: i64) {
        if self.waiting.len() == self.written {
            self.since = now;
        }
        self.waiting.push(sentence);
    }

    /// The program has the conversation, with what was written to it.
    pub(super) fn heard(&mut self) -> bool {
        let heard = std::mem::take(&mut self.written);
        self.waiting.drain(..heard.min(self.waiting.len()));
        heard > 0
    }

    /// Written again with the next message: the program left before it said it had them.
    pub(super) fn again(&mut self) {
        self.written = 0;
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn due(&self, now: i64) -> bool {
        self.waiting.len() > self.written && now - self.since >= GATHER_MS
    }

    /// Whether time matters: something is still to be written.
    pub(super) fn pending(&self) -> bool {
        self.waiting.len() > self.written
    }
}

impl Conductor {
    /// Whether the clock matters to it: a program runs, or news waits to be told.
    #[must_use]
    pub fn needs_time(&self) -> bool {
        self.process.is_some() || self.news.pending()
    }

    /// Writes all that was not written yet as one message.
    pub(super) fn tell_news(&mut self) -> Vec<Effect> {
        // What a program left without is not lost with it.
        if self.process.is_none() {
            self.news.again();
        }
        let fresh = &self.news.waiting[self.news.written..];
        if fresh.is_empty() {
            return Vec::new();
        }
        let words = fresh.join("\n");
        self.news.written = self.news.waiting.len();
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        self.deliver(line.to_string())
    }
}
