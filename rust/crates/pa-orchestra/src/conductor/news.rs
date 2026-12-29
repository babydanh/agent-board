//! What ended on other machines, until the conductor has been told: it wakes a sleeping one once,
//! with what came close together, and is kept over a restart.

use serde_json::json;

use super::memory::asks_notes;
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
    /// The messages the first of them were written in, each with how many it holds; they wait for
    /// the program to say it has them.
    written: Vec<(String, usize)>,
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

    fn told(&self) -> usize {
        self.written.iter().map(|(_, count)| count).sum()
    }

    pub(super) fn add(&mut self, sentence: String, now: i64) {
        if self.waiting.len() == self.told() {
            self.since = now;
        }
        self.waiting.push(sentence);
    }

    /// The program has the conversation, with what was written to it.
    pub(super) fn heard(&mut self) -> bool {
        let heard = self.told();
        self.written.clear();
        self.hear(heard)
    }

    /// The program has this one message.
    pub(super) fn heard_in(&mut self, line: &str) {
        if self.written.first().is_some_and(|(first, _)| first == line) {
            let (_, heard) = self.written.remove(0);
            self.hear(heard);
        }
    }

    fn hear(&mut self, heard: usize) -> bool {
        self.lost = 0;
        self.waiting.drain(..heard.min(self.waiting.len()));
        heard > 0
    }

    /// Written again with the next message: the program left before it said it had them.
    pub(super) fn again(&mut self) {
        self.written.clear();
        self.lost = 0;
    }

    /// The program ended: what it did not say it had goes out by itself, a few times.
    pub(super) fn unheard(&mut self, now: i64) {
        if !self.written.is_empty() && self.lost < MAX_AGAIN {
            self.lost += 1;
            self.written.clear();
            self.since = now;
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn due(&self, now: i64) -> bool {
        self.pending() && now - self.since >= GATHER_MS
    }

    /// Whether time matters: something is still to be written.
    pub(super) fn pending(&self) -> bool {
        self.waiting.len() > self.told()
    }
}

fn line(words: &str) -> String {
    json!({ "type": "user", "message": { "role": "user", "content": words } }).to_string()
}

impl Conductor {
    /// What waits for a program, and what was written to one that has not said it has it. News is
    /// kept apart.
    pub(super) fn undelivered(&self) -> Vec<String> {
        let news = |line: &&String| self.news.written.iter().any(|(one, _)| one == *line);
        let written = self.process.iter().flat_map(|p| &p.unconfirmed);
        let lines = written.filter(|line| !news(line)).chain(&self.queued);
        // Nobody waits for the notes after a restart of the app: their answer would pass for a report.
        lines.filter(|line| !asks_notes(line)).cloned().collect()
    }

    /// Whether the clock matters to it: a program runs, or news waits to be told.
    #[must_use]
    pub fn needs_time(&self) -> bool {
        self.process.is_some() || self.news.pending()
    }

    /// Writes all that was not written yet as one message.
    pub(super) fn tell_news(&mut self) -> Vec<Effect> {
        let fresh = &self.news.waiting[self.news.told()..];
        if fresh.is_empty() {
            return Vec::new();
        }
        let (line, count) = (line(&fresh.join("\n")), fresh.len());
        self.news.written.push((line.clone(), count));
        self.deliver(line)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A screen confirms one message at a time, as each is typed into its prompt.
    #[test]
    fn news_typed_into_the_screen_is_not_told_again() {
        let mut c = Conductor::head("o1", "Tổng", "/w", 0);
        c.show_screen().unwrap();
        let g = c.generation;
        let feed = |c: &mut Conductor, subtype: &str| {
            let event = json!({ "type": "screen", "subtype": subtype });
            c.line(g, event.to_string().as_bytes(), 1);
        };
        feed(&mut c, "ready");
        for (news, now) in [("Tin 1", 10_000), ("Tin 2", 20_000)] {
            c.news.add(news.to_owned(), 0);
            assert_eq!(c.tick(now, 3_600_000).len(), 1, "{news}");
            // A turn of the user's own ends before the prompt is free.
            let over = json!({ "type": "result", "subtype": "success", "is_error": false });
            c.line(g, over.to_string().as_bytes(), now);
        }
        assert!(c.undelivered().is_empty(), "news is kept apart");
        feed(&mut c, "written");
        assert_eq!(c.news.waiting, ["Tin 2"]);
        feed(&mut c, "written");
        assert_eq!(c.news.waiting.len(), 0);
        c.exited(g, "", 30_000);
        assert_eq!(c.tick(90_000, 3_600_000).len(), 0);
    }
}
