//! How many workers have a program at once on this computer. A message to one without a place
//! waits: an idle program is told to leave for it at once, else it goes out when one ends. A
//! conductor needs no place: the user always reaches it. A worker that waits for the user holds none:
//! one with an open question, or at rest in a terminal the user types in.

use super::{Conductor, Effect};

/// No limit by number: then one worker starts at a time, so that the machine is measured between.
pub const NO_LIMIT: u32 = u32::MAX;

/// A message that waited may start on a session of another program only while that program is
/// still away: `check` gets the session and its account's folder.
pub fn refuse_busy(
    all: &mut [Conductor],
    most: u32,
    check: impl Fn(&str, Option<&str>) -> Result<(), String>,
) -> bool {
    let mut any = false;
    let full = places_held(all) >= most as usize;
    let next = |one: &&mut Conductor| one.waits_for_seat() && !(full && one.is_worker());
    for one in all.iter_mut().filter(next) {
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

/// The places in use: workers with a program that is not waiting for the user.
pub(crate) fn places_held(all: &[Conductor]) -> usize {
    all.iter().filter(|one| one.holds_place()).count()
}

/// Whether a worker waits for a place already: new work does not take the next one from it.
pub(crate) fn place_wanted(all: &[Conductor]) -> bool {
    let waits = |one: &Conductor| one.waits_for_seat() && one.needs_place();
    all.iter().any(waits)
}

/// Starts the conductors that wait, gives the free places to the workers that do, longest wait
/// first, makes room by closing idle ones, and tells the others whether their next message may
/// start a program. Heavy work takes no place while other heavy work runs. What to write is by
/// conductor id.
pub fn seat(all: &mut [Conductor], most: u32, now: i64) -> Vec<(String, Vec<Effect>)> {
    seat_held(all, most, false, now)
}

/// The same; `full` while the machine is, or one was started only now: no worker gets a program
/// then, but one if none has.
pub fn seat_held(
    all: &mut [Conductor],
    most: u32,
    full: bool,
    now: i64,
) -> Vec<(String, Vec<Effect>)> {
    let mut held = full && places_held(all) > 0;
    let mut free = (most as usize).saturating_sub(places_held(all));
    let mut leaving = all.iter().filter(|one| one.leaving()).count();
    let mut told = Vec::new();
    let mut waiting: Vec<usize> = (0..all.len())
        .filter(|at| all[*at].waits_for_seat())
        .collect();
    waiting.sort_by_key(|at| all[*at].since());
    let mut heavy = all.iter().any(Conductor::runs_heavy);
    for at in waiting {
        if heavy && all[at].has_heavy() {
            continue;
        }
        let needs = all[at].needs_place();
        if held && needs {
            continue;
        }
        if free > 0 || !needs {
            free -= usize::from(needs);
            held |= (full || most == NO_LIMIT) && needs;
            let effects = all[at].spawn();
            heavy |= all[at].runs_heavy();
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
    let waits = all
        .iter()
        .filter(|one| one.waits_for_seat() && one.needs_place());
    let longest = waits.map(Conductor::since).min();
    for one in all {
        let turn = !(heavy && one.has_heavy() && one.lacks_program());
        let longer = longest.is_some_and(|since| since < one.since());
        one.yields = one.is_worker() && (longer || !turn);
        one.may_spawn = free > 0 && turn && !held;
    }
    told
}

impl Conductor {
    /// A message or a wanted screen waits for one of the places of the programs.
    pub(super) fn waits_for_seat(&self) -> bool {
        (self.process.is_none() && !self.queued.is_empty()) || self.lacks_screen()
    }

    /// What it was told has no program to go to: it does not work yet.
    pub(super) fn lacks_program(&self) -> bool {
        !self.queued.is_empty() && self.process.as_ref().is_none_or(|p| p.closing)
    }

    /// A worker told to work that has no program for it. A conductor waits for no place.
    pub(super) fn waits_for_place(&self) -> bool {
        self.is_worker() && self.lacks_program()
    }

    /// It is to work at once; an empty terminal only waits for the user.
    pub(super) fn needs_place(&self) -> bool {
        self.is_worker() && !self.queued.is_empty()
    }

    fn holds_place(&self) -> bool {
        let there = |p: &super::Process| p.busy || p.shown == super::screen::Shown::Hidden;
        self.is_worker() && self.process.as_ref().is_some_and(there) && !self.waits_for_user()
    }

    /// Its program stands still until the user answers, here or in its own screen.
    pub(super) fn waits_for_user(&self) -> bool {
        !self.asks.is_empty() || self.process.as_ref().is_some_and(|p| p.asks_there)
    }

    /// Whether its program may be started now.
    pub(super) fn may_start(&self) -> bool {
        self.may_spawn || !self.is_worker()
    }

    fn leaving(&self) -> bool {
        self.holds_place() && self.process.as_ref().is_some_and(|p| p.closing)
    }

    /// Its program only waits to be spoken to, and holds a place.
    fn idle(&self, now: i64) -> bool {
        let quiet =
            |p: &super::Process| p.commands.is_empty() || now - p.since >= super::COMMANDS_MS;
        let open = |p: &super::Process| !p.closing && quiet(p);
        self.holds_place() && self.process.as_ref().is_some_and(open) && !self.keeps_process()
    }
}
