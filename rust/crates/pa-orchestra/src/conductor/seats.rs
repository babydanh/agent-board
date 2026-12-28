//! How many conductors have a program at once on this computer. A message to one without a place
//! waits: an idle program is told to leave for it at once, else it goes out when one ends.

use super::{Conductor, Effect};

/// A message that waited may start on a session of another program only while that program is
/// still away: `check` gets the session and its account's folder.
pub fn refuse_busy(
    all: &mut [Conductor],
    most: u32,
    check: impl Fn(&str, Option<&str>) -> Result<(), String>,
) -> bool {
    let mut any = false;
    if all.iter().filter(|one| one.has_process()).count() >= most as usize {
        return any;
    }
    for one in all.iter_mut().filter(|one| one.waits_for_seat()) {
        let refused = one
            .session_to_check()
            .and_then(|session| check(session, one.account_dir()).err());
        if let Some(reason) = refused {
            one.queued.clear();
            one.error = Some(reason);
            one.changed();
            any = true;
        }
    }
    any
}

/// Gives the free places to the conductors that wait, makes room by closing idle programs, and
/// tells the others whether their next message may start one. What to write is by conductor id.
pub fn seat(all: &mut [Conductor], most: u32, now: i64) -> Vec<(String, Vec<Effect>)> {
    let live = all.iter().filter(|one| one.has_process()).count();
    let mut free = (most as usize).saturating_sub(live);
    let mut leaving = all.iter().filter(|one| one.leaving()).count();
    let mut told = Vec::new();
    for at in 0..all.len() {
        if !all[at].waits_for_seat() {
            continue;
        }
        if free > 0 {
            free -= 1;
            let effects = all[at].spawn();
            told.push((all[at].id.clone(), effects));
        } else if leaving > 0 {
            leaving -= 1;
        } else {
            // One the user looks at goes last.
            let idle = |seen: bool| {
                all.iter()
                    .position(|one| one.idle(now) && one.screen == seen)
            };
            let Some(idle) = idle(false).or_else(|| idle(true)) else {
                continue;
            };
            let idle = &mut all[idle];
            idle.screen = false;
            let effects = idle.close(now);
            told.push((idle.id.clone(), effects));
        }
    }
    for one in all {
        one.may_spawn = free > 0;
    }
    told
}

impl Conductor {
    /// A message or a wanted screen waits for one of the places of the programs.
    pub(super) fn waits_for_seat(&self) -> bool {
        (self.process.is_none() && !self.queued.is_empty()) || self.lacks_screen()
    }

    fn leaving(&self) -> bool {
        self.process.as_ref().is_some_and(|p| p.closing)
    }

    /// Its program only waits to be spoken to.
    fn idle(&self, now: i64) -> bool {
        let quiet =
            |p: &super::Process| p.commands.is_empty() || now - p.since >= super::COMMANDS_MS;
        let open = |p: &super::Process| !p.closing && quiet(p);
        self.process.as_ref().is_some_and(open) && !self.keeps_process()
    }
}
