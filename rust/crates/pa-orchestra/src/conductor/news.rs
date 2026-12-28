//! What ended on other machines, until the conductor has been told: it wakes a sleeping one once,
//! with what came close together, and is kept over a restart.

use serde_json::json;

use super::{Conductor, Effect};

/// How long the first piece of news waits for more.
const GATHER_MS: i64 = 5_000;
/// How often it is written again to programs that end before they have it.
const MAX_AGAIN: u8 = 2;

#[derive(Debug, Default)]
pub(super) struct News {
    /// Not yet known to have reached the program.
    pub(super) waiting: Vec<String>,
    /// When the oldest one not yet written came.
    since: i64,
    /// How many of them were written, and wait for the program to say it has them.
    written: usize,
    /// How many programs in a row ended without it.
    lost: u8,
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
        self.lost = 0;
        let heard = std::mem::take(&mut self.written);
        self.waiting.drain(..heard.min(self.waiting.len()));
        heard > 0
    }

    /// Written again with the next message: the program left before it said it had them.
    pub(super) fn again(&mut self) {
        self.written = 0;
        self.lost = 0;
    }

    /// The program ended: what it did not say it had goes out by itself, a few times.
    pub(super) fn unheard(&mut self, now: i64) {
        if self.written > 0 && self.lost < MAX_AGAIN {
            self.lost += 1;
            self.written = 0;
            self.since = now;
        }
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

fn line(words: &str) -> String {
    json!({ "type": "user", "message": { "role": "user", "content": words } }).to_string()
}

impl Conductor {
    /// What waits for a program, and what was written to one that has not said it has it. News is
    /// kept apart.
    pub(super) fn undelivered(&self) -> Vec<String> {
        let news = line(&self.news.waiting[..self.news.written].join("\n"));
        let written = self.process.iter().flat_map(|p| &p.unconfirmed);
        let lines = written.filter(|line| **line != news).chain(&self.queued);
        lines.cloned().collect()
    }

    /// Whether the clock matters to it: a program runs, or news waits to be told.
    #[must_use]
    pub fn needs_time(&self) -> bool {
        self.process.is_some() || self.news.pending()
    }

    /// Writes all that was not written yet as one message.
    pub(super) fn tell_news(&mut self) -> Vec<Effect> {
        let fresh = &self.news.waiting[self.news.written..];
        if fresh.is_empty() {
            return Vec::new();
        }
        let line = line(&fresh.join("\n"));
        self.news.written = self.news.waiting.len();
        self.deliver(line)
    }
}
