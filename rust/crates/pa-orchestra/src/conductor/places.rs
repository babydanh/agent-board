//! The places of this computer: how many children work on it at once, over every conductor. A
//! press lists what may start; a part that finds no place waits and is asked for again later.

use serde_json::json;

use super::{Conductor, Effect};
use crate::wire::{ChatBody, JobState};

/// Why a part that may start does not yet.
const NO_ROOM: &str = "Đợi chỗ trên máy này";

#[derive(Debug)]
pub(super) struct Places {
    /// Places this conductor may fill: the limit less what the others hold.
    room: u32,
    /// Titles of the parts that wait for a place.
    pub(super) held: Vec<String>,
    /// (tool use, title) of the children let start that are not there yet; `""` is a place kept
    /// for a part the model was just told to start.
    starting: Vec<(String, String)>,
}

impl Default for Places {
    fn default() -> Self {
        Self {
            room: u32::MAX,
            held: Vec::new(),
            starting: Vec::new(),
        }
    }
}

impl Places {
    /// Takes the places for one starting call, or notes its parts as waiting.
    pub(super) fn take(&mut self, running: u32, tool_use: &str, titles: &[String]) -> bool {
        let kept = |(by, title): &(String, String)| by.is_empty() && titles.contains(title);
        let mine = self.starting.iter().filter(|one| kept(one)).count();
        let taken = running as usize + self.starting.len() - mine;
        let free = (self.room as usize).saturating_sub(taken);
        // A call without a name still starts one child.
        if titles.len().max(1) > free {
            // A part waits or has a place, never both.
            self.starting.retain(|one| !kept(one));
            for title in titles {
                if !self.held.contains(title) {
                    self.held.push(title.clone());
                }
            }
            return false;
        }
        self.starting.retain(|one| !kept(one));
        self.held.retain(|title| !titles.contains(title));
        let named = titles.iter();
        self.starting
            .extend(named.map(|title| (tool_use.to_owned(), title.clone())));
        true
    }

    /// The child is there now, and counted as a job.
    pub(super) fn started(&mut self, title: &str) {
        let at = self.starting.iter().position(|(_, one)| one == title);
        if let Some(at) = at {
            self.starting.remove(at);
        }
    }

    /// The starting call failed.
    pub(super) fn failed(&mut self, tool_use: &str) {
        self.starting.retain(|(by, _)| by != tool_use);
    }

    /// The turn or the program is over: who has not started by now is not coming.
    pub(super) fn release(&mut self) {
        self.starting.clear();
    }

    /// The user dropped or stopped this part.
    pub(super) fn forget(&mut self, title: &str) {
        self.held.retain(|one| one != title);
        self.starting.retain(|(_, one)| one != title);
    }

    pub(super) fn clear(&mut self) {
        self.held.clear();
        self.starting.clear();
    }
}

impl Conductor {
    /// Children that work on this computer now.
    pub(super) fn here(&self) -> u32 {
        let here = self.jobs.iter().filter(|job| {
            job.wire.machine.is_none() && matches!(job.wire.state, JobState::Run | JobState::Ask)
        });
        u32::try_from(here.count()).unwrap_or(u32::MAX)
    }

    /// Places of this computer it holds.
    #[must_use]
    pub fn occupied(&self) -> u32 {
        let starting = u32::try_from(self.places.starting.len()).unwrap_or(u32::MAX);
        self.here().saturating_add(starting)
    }

    /// A part found no place: its card says so.
    pub(super) fn show_held(&mut self) {
        for job in &mut self.jobs {
            if job.wire.state == JobState::Wait && self.places.held.contains(&job.wire.title) {
                job.wire.reason = Some(NO_ROOM.to_owned());
            }
        }
        self.changed();
    }

    /// Says which waiting parts may start now; nothing when none may.
    fn call_held(&mut self, now: i64) -> Vec<Effect> {
        // A closing program takes no more work; its exit is followed by another hand out.
        if self.process.as_ref().is_some_and(|p| p.closing) {
            return Vec::new();
        }
        let free = self.places.room.saturating_sub(self.occupied()) as usize;
        let count = free.min(self.places.held.len());
        if count == 0 {
            return Vec::new();
        }
        let next: Vec<String> = self.places.held.drain(..count).collect();
        let kept = next.iter().map(|title| (String::new(), title.clone()));
        self.places.starting.extend(kept);
        let quoted: Vec<String> = next.iter().map(|title| format!("\"{title}\"")).collect();
        let words = [
            "Máy này đã có chỗ: gọi lại để bắt đầu các phần ",
            &quoted.join(", "),
            ".",
        ]
        .concat();
        let text = format!("Bắt đầu tiếp: {}", quoted.join(", "));
        self.say(ChatBody::User { text }, now);
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        self.deliver(line.to_string())
    }
}

/// Shares out the `limit` places of this computer, and returns what to write to the conductors
/// whose waiting parts may start now, by conductor id.
pub fn hand_out(all: &mut [Conductor], limit: u32, now: i64) -> Vec<(String, Vec<Effect>)> {
    let mut told = Vec::new();
    for at in 0..all.len() {
        let total: u32 = all.iter().map(Conductor::occupied).sum();
        let conductor = &mut all[at];
        conductor.places.room = limit.saturating_sub(total - conductor.occupied());
        let effects = conductor.call_held(now);
        if !effects.is_empty() {
            told.push((conductor.id().to_owned(), effects));
        }
    }
    told
}
