//! A program in a terminal of the app instead of a hidden one; see [`crate::screen`].

use serde_json::{Value, json};

use super::{Conductor, Effect};
use crate::job::clip;
use crate::question::Pending;
use crate::wire::{ChatBody, Engine};

/// How many times longer than a hidden program a screen the user looks at may rest.
const LONGER: i64 = 10;
const NO_SCREEN: &str = "Chỉ Tổng, dự án của Tổng và thợ, chạy Claude Code, mới có cmd";
const ELSEWHERE: &str = "Thợ đang làm ở máy khác: đợi xong rồi mở cmd";

/// In place of a request's name: a question that stands in a terminal takes no reply over a stream.
pub(super) const ON_SCREEN: &str = "screen";

/// The line that answers it.
pub(super) fn answered(decided: &[String]) -> String {
    let words = format!("(App) Trả lời câu vừa hỏi — {}", decided.join("; "));
    crate::screen::instead(&words)
}

/// Where a program shows itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    /// Nowhere: it is spoken to over its streams.
    Hidden,
    /// In a terminal that has nothing to see yet.
    Opening,
    /// In a terminal.
    Screen,
}

impl Conductor {
    /// The user wants to see and type in its Claude Code. It opens once the hidden one rests.
    ///
    /// # Errors
    /// This conductor has no screen.
    pub fn show_screen(&mut self) -> Result<Vec<Effect>, &'static str> {
        // One that stands alone starts subagents, which only a hidden program tells of.
        let below = self.is_lead() || self.parent.is_some();
        if !below || self.engine() != Engine::Claude {
            return Err(NO_SCREEN);
        }
        if self.elsewhere.is_some() {
            return Err(ELSEWHERE);
        }
        self.screen = true;
        self.touch();
        if self.process.is_none() {
            // With words that wait for a place it waits with them.
            return Ok(if self.may_start() || !self.needs_place() {
                self.spawn()
            } else {
                Vec::new()
            });
        }
        Ok(self.swap_hidden())
    }

    /// The user looks elsewhere: the screen stays a moment, or until its turn is over.
    pub fn hide_screen(&mut self, now: i64) {
        self.screen = false;
        if let Some(process) = &mut self.process
            && process.shown != Shown::Hidden
        {
            process.since = process.since.max(now);
        }
        self.touch();
    }

    /// A screen is wanted and none is there.
    pub(super) fn lacks_screen(&self) -> bool {
        self.screen && self.process.is_none()
    }

    /// The user wants to see its program, now or as soon as it rests.
    pub(crate) fn wants_screen(&self) -> bool {
        self.screen
    }

    /// Whether its program is seen in a terminal now.
    pub(super) fn is_shown(&self) -> bool {
        let shown = |p: &super::Process| p.shown == Shown::Screen && !p.closing;
        self.process.as_ref().is_some_and(shown)
    }

    pub(super) fn has_screen(&self) -> bool {
        let screen = |p: &super::Process| p.shown != Shown::Hidden;
        self.process.as_ref().is_some_and(screen)
    }

    /// How long its program may rest.
    pub(super) fn patience(&self, idle_ms: i64) -> i64 {
        if self.screen && self.has_screen() {
            idle_ms.saturating_mul(LONGER)
        } else {
            idle_ms
        }
    }

    /// Puts the wanted screen in the place of a hidden program that rests.
    pub(super) fn swap_hidden(&mut self) -> Vec<Effect> {
        let resting = !self.keeps_process() && !self.noting.asked;
        let hidden = self.process.take_if(|p| {
            // What it has not heard yet would go with it.
            let free = !p.closing && p.commands.is_empty() && p.unconfirmed.is_empty();
            self.screen && resting && free && p.shown == Shown::Hidden
        });
        let Some(process) = hidden else {
            return Vec::new();
        };
        let generation = process.generation;
        let mut effects = vec![Effect::Kill { generation }];
        effects.extend(self.spawn());
        effects
    }

    /// A question it asks in its terminal is one of the app's too: nobody may be looking there.
    pub(super) fn ask_from_screen(&mut self, call: &Value) {
        let request = json!({ "tool_name": call["name"], "tool_use_id": call["id"],
            "input": call["input"] });
        let id = self.new_id('a');
        self.asks
            .extend(Pending::new(ON_SCREEN, &request, None, id));
        self.touch();
    }

    /// What the app itself tells of a screen.
    pub(super) fn on_screen(&mut self, event: &Value, now: i64) {
        let Some(process) = &mut self.process else {
            return;
        };
        match event["subtype"].as_str() {
            Some("ready") => {
                process.shown = Shown::Screen;
                process.since = now;
                self.touch();
            }
            Some("typing") => process.since = now,
            // One of the app's messages is in the prompt, and sent.
            Some("written") => {
                process.busy = true;
                self.confirm(Some(1));
                self.touch();
            }
            Some(subtype @ ("asks" | "answered")) => {
                process.asks_there = subtype == "asks";
                if subtype == "answered" {
                    self.asks.retain(|ask| ask.request_id != ON_SCREEN);
                }
                self.touch();
            }
            Some("session") if event["session_id"].as_str() != self.session.as_deref() => {
                // Cleared there. The new one has no file until its first turn names it.
                if self.session.take().is_some() {
                    self.context = None;
                    self.changed();
                }
            }
            Some("typed") => {
                let jobs = self.jobs.iter().any(|job| job.wire.state.is_active());
                if !jobs {
                    self.start_turn();
                }
                self.error = None;
                self.signed_out = false;
                let text = clip(event["text"].as_str().unwrap_or(""), super::MAX_CHAT_BYTES);
                self.say(ChatBody::User { text }, now);
            }
            _ => {}
        }
    }
}
