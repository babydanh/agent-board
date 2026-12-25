//! Where each part of a plan runs. Pure: the same plan and places always give the same answer.
//!
//! Parts joined by `after` or by a shared file are one group: one machine, one after the other,
//! so nothing has to cross between machines. For a group, the first rule that fits decides:
//! the user's choice, needs this computer, the switches, heavy, a free place.

use std::collections::BTreeMap;

use pa_orchestra::contract::route::HOME;
use pa_orchestra::wire::PlanPart;

const CHOSEN: &str = "Bạn chọn";
const NEEDS_HOME: &str = "Cần máy này";
const NOWHERE_ELSE: &str = "Không có máy khác đang bật";
const HEAVY: &str = "Việc nặng";
const HOME_FREE: &str = "Máy này còn chỗ";
const HOME_FULL: &str = "Máy này đã kín";
const ALL_FULL: &str = "Đợi chỗ trống";
const ONLY_HOME: &str = "Bạn để chỉ máy nhà";
const ONLY_CLOUD: &str = "Bạn để chỉ cloud";
const ONLY_THAT: &str = "Bạn để chỉ máy đó";
const IN_ORDER: &str = " · chạy lần lượt";
const HOME_SHORT: &str = "Máy nhà hết RAM";
const WAIT_FOR_HOME: &str = "Đợi máy nhà nhẹ bớt";

/// A machine as the switches and limits leave it; `""` is this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) machine: String,
    pub(super) on: bool,
    /// Children it can still take.
    pub(super) free: u32,
}

#[derive(Debug, Default)]
pub(super) struct Choice {
    /// One machine for every part.
    pub(super) run_at: Option<String>,
    /// By job id.
    pub(super) by_job: BTreeMap<String, String>,
    /// "home", "cloud" or a machine's name; without it, the app picks.
    pub(super) mode: Option<String>,
    /// Less memory is free here than the user wants kept: nothing new starts here by itself.
    pub(super) home_short: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Placed {
    pub(super) job_ids: Vec<String>,
    /// `None`: this computer.
    pub(super) machine: Option<String>,
    pub(super) reason: String,
}

/// Whether two parts have to share a machine.
fn joined(a: &PlanPart, b: &PlanPart) -> bool {
    a.after.contains(&b.job_id)
        || b.after.contains(&a.job_id)
        || a.files.iter().any(|file| b.files.contains(file))
}

/// The parts that go together, each group in plan order.
fn groups(parts: &[PlanPart]) -> Vec<Vec<&PlanPart>> {
    let mut groups: Vec<Vec<&PlanPart>> = Vec::new();
    for part in parts {
        let (with, apart): (Vec<_>, Vec<_>) = groups
            .into_iter()
            .partition(|group| group.iter().any(|other| joined(part, other)));
        let mut group: Vec<&PlanPart> = with.into_iter().flatten().collect();
        group.push(part);
        groups = apart;
        groups.push(group);
    }
    let at = |part: &PlanPart| parts.iter().position(|p| p.job_id == part.job_id);
    for group in &mut groups {
        group.sort_by_key(|part| at(part));
    }
    groups.sort_by_key(|group| group.first().and_then(|part| at(part)));
    groups
}

/// The other machine that is on and has the most room; the first by name among equals.
fn roomiest(places: &[Place]) -> Option<&str> {
    let remote = places
        .iter()
        .filter(|p| p.machine != HOME && p.on && p.free > 0);
    let best = remote.max_by(|a, b| a.free.cmp(&b.free).then_with(|| b.machine.cmp(&a.machine)));
    best.map(|place| place.machine.as_str())
}

fn decide<'a>(
    group: &[&PlanPart],
    places: &'a [Place],
    choice: &'a Choice,
) -> (&'a str, &'static str) {
    let usable = |name: &str| name == HOME || places.iter().any(|p| p.machine == name && p.on);
    let chosen = group
        .iter()
        .find_map(|part| choice.by_job.get(&part.job_id));
    if let Some(machine) = chosen.or(choice.run_at.as_ref())
        && usable(machine)
    {
        return (machine, CHOSEN);
    }
    if group.iter().any(|part| part.home) {
        let short = choice.home_short && choice.mode.is_none();
        return (HOME, if short { WAIT_FOR_HOME } else { NEEDS_HOME });
    }
    if let Some(mode) = &choice.mode {
        return by_mode(mode, places);
    }
    if choice.home_short {
        // Every machine full: it waits for the first that is on.
        let first_on = || places.iter().find(|p| p.machine != HOME && p.on);
        let remote = roomiest(places).or_else(|| first_on().map(|p| p.machine.as_str()));
        return remote.map_or((HOME, WAIT_FOR_HOME), |machine| (machine, HOME_SHORT));
    }
    if !places.iter().any(|p| p.machine != HOME && p.on) {
        return (HOME, NOWHERE_ELSE);
    }
    let remote = roomiest(places);
    if let (true, Some(machine)) = (group.iter().any(|part| part.heavy), remote) {
        return (machine, HEAVY);
    }
    let home = places.iter().find(|p| p.machine == HOME);
    if home.is_some_and(|p| p.on && p.free > 0) {
        return (HOME, HOME_FREE);
    }
    remote.map_or((HOME, ALL_FULL), |machine| (machine, HOME_FULL))
}

/// The user's standing choice; a part that needs this computer never gets here.
fn by_mode<'a>(mode: &'a str, places: &'a [Place]) -> (&'a str, &'static str) {
    let on = |p: &&Place| p.machine != HOME && p.on;
    match mode {
        "home" => (HOME, ONLY_HOME),
        // Every machine full: it waits for the first that is on, never comes home.
        "cloud" => roomiest(places)
            .or_else(|| places.iter().find(on).map(|p| p.machine.as_str()))
            .map_or((HOME, NOWHERE_ELSE), |machine| (machine, ONLY_CLOUD)),
        name if places.iter().filter(on).any(|p| p.machine == name) => (mode, ONLY_THAT),
        _ => (HOME, NOWHERE_ELSE),
    }
}

pub(super) fn route(parts: &[PlanPart], places: &[Place], choice: &Choice) -> Vec<Placed> {
    let mut places = places.to_vec();
    let mut answer = Vec::new();
    for group in groups(parts) {
        let (machine, reason) = decide(&group, &places, choice);
        let machine = machine.to_owned();
        let order = if group.len() > 1 { IN_ORDER } else { "" };
        if let Some(place) = places.iter_mut().find(|p| p.machine == machine) {
            place.free = place.free.saturating_sub(1);
        }
        answer.push(Placed {
            job_ids: group.iter().map(|part| part.job_id.clone()).collect(),
            machine: (machine != HOME).then_some(machine),
            reason: format!("{reason}{order}"),
        });
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str) -> PlanPart {
        PlanPart {
            job_id: id.to_owned(),
            title: id.to_owned(),
            after: Vec::new(),
            files: Vec::new(),
            heavy: false,
            home: false,
            task: String::new(),
        }
    }

    fn place(machine: &str, on: bool, free: u32) -> Place {
        Place {
            machine: machine.to_owned(),
            on,
            free,
        }
    }

    /// Where the only part goes, and why.
    fn one(part: PlanPart, places: &[Place], choice: &Choice) -> (Option<String>, String) {
        let only = route(&[part], places, choice).remove(0);
        (only.machine, only.reason)
    }

    #[test]
    fn short_of_memory_parts_leave_this_computer_unless_they_cannot_or_were_told() {
        let places = [place("", true, 3), place("danh3", true, 0)];
        let short = Choice {
            home_short: true,
            ..Choice::default()
        };
        let needs = PlanPart {
            home: true,
            ..part("a")
        };
        assert_eq!(
            one(part("a"), &places, &short),
            (Some("danh3".to_owned()), "Máy nhà hết RAM".to_owned())
        );
        assert_eq!(
            one(needs, &places, &short),
            (None, "Đợi máy nhà nhẹ bớt".to_owned())
        );
        assert_eq!(
            one(part("a"), &places[..1], &short),
            (None, "Đợi máy nhà nhẹ bớt".to_owned())
        );
        let told = Choice {
            mode: Some("home".to_owned()),
            ..short
        };
        assert_eq!(one(part("a"), &places, &told).0, None);
        assert_eq!(one(part("a"), &places, &told).1, "Bạn để chỉ máy nhà");
    }

    #[test]
    fn one_row_per_rule_and_per_tie() {
        let heavy = PlanPart {
            heavy: true,
            ..part("a")
        };
        let needs = PlanPart {
            home: true,
            heavy: true,
            ..part("a")
        };
        let all = [
            place("", true, 3),
            place("danh4", true, 2),
            place("danh3", true, 2),
        ];
        let full = [place("", true, 0), place("danh3", true, 1)];
        let off = [place("", true, 3), place("danh3", false, 2)];
        let none = [place("", true, 0), place("danh3", true, 0)];
        let home_off = [place("", false, 3), place("danh3", true, 1)];
        let run_at = |machine: &str| Choice {
            run_at: Some(machine.to_owned()),
            ..Choice::default()
        };
        let usual = Choice::default();
        let table = [
            (part("a"), &all[..], run_at("danh4"), Some("danh4"), CHOSEN),
            (heavy.clone(), &all[..], run_at(""), None, CHOSEN),
            (part("a"), &off[..], run_at("danh3"), None, NOWHERE_ELSE),
            (needs, &all[..], Choice::default(), None, NEEDS_HOME),
            (
                heavy.clone(),
                &off[..],
                Choice::default(),
                None,
                NOWHERE_ELSE,
            ),
            (
                heavy.clone(),
                &all[..],
                Choice::default(),
                Some("danh3"),
                HEAVY,
            ),
            (heavy, &none[..], Choice::default(), None, ALL_FULL),
            (part("a"), &all[..], usual, None, HOME_FREE),
            (
                part("a"),
                &full[..],
                Choice::default(),
                Some("danh3"),
                HOME_FULL,
            ),
            (
                part("a"),
                &home_off[..],
                Choice::default(),
                Some("danh3"),
                HOME_FULL,
            ),
            (part("a"), &none[..], Choice::default(), None, ALL_FULL),
        ];
        for (row, (part, places, choice, machine, reason)) in table.into_iter().enumerate() {
            let expected = (machine.map(str::to_owned), reason.to_owned());
            assert_eq!(one(part, places, &choice), expected, "row {row}");
        }
    }

    #[test]
    fn the_chosen_mode_places_every_new_part() {
        let all = [
            place("", true, 3),
            place("danh3", true, 0),
            place("danh4", true, 2),
        ];
        let mode = |one: &str| Choice {
            mode: Some(one.to_owned()),
            ..Choice::default()
        };
        let needs = PlanPart {
            home: true,
            ..part("a")
        };
        let off = [place("", true, 3), place("danh3", false, 2)];
        let table = [
            (part("a"), &all[..], mode("home"), None, ONLY_HOME),
            (
                part("a"),
                &all[..],
                mode("cloud"),
                Some("danh4"),
                ONLY_CLOUD,
            ),
            (needs, &all[..], mode("cloud"), None, NEEDS_HOME),
            (part("a"), &off[..], mode("cloud"), None, NOWHERE_ELSE),
            (part("a"), &all[..], mode("danh3"), Some("danh3"), ONLY_THAT),
            (part("a"), &off[..], mode("danh3"), None, NOWHERE_ELSE),
        ];
        for (row, (part, places, choice, machine, reason)) in table.into_iter().enumerate() {
            let expected = (machine.map(str::to_owned), reason.to_owned());
            assert_eq!(one(part, places, &choice), expected, "row {row}");
        }
    }

    #[test]
    fn joined_parts_share_a_machine_in_plan_order_and_take_one_place() {
        let shared = |id: &str| PlanPart {
            files: vec!["a.rs".to_owned()],
            ..part(id)
        };
        let after = PlanPart {
            after: vec!["b".to_owned()],
            ..part("d")
        };
        let parts = [shared("a"), part("b"), shared("c"), after, part("e")];
        let two = [place("", true, 2), place("danh3", true, 1)];
        let answer = route(&parts, &two, &Choice::default());
        let jobs: Vec<&[String]> = answer.iter().map(|p| p.job_ids.as_slice()).collect();
        assert_eq!(jobs, [&["a", "c"][..], &["b", "d"], &["e"]]);
        assert_eq!(answer[0].reason, format!("{HOME_FREE}{IN_ORDER}"));
        assert_eq!(answer[2].machine.as_deref(), Some("danh3"));
    }

    #[test]
    fn a_choice_for_one_part_moves_its_group() {
        let after = PlanPart {
            after: vec!["a".to_owned()],
            ..part("b")
        };
        let choice = Choice {
            by_job: BTreeMap::from([("b".to_owned(), "danh3".to_owned())]),
            ..Choice::default()
        };
        let two = [place("", true, 3), place("danh3", true, 1)];
        let answer = route(&[part("a"), after], &two, &choice);
        assert_eq!(answer.len(), 1);
        assert_eq!(answer[0].machine.as_deref(), Some("danh3"));
    }
}
