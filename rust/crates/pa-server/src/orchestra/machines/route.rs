//! Where each part of a plan runs. Pure: the same plan and places always give the same answer.
//!
//! Parts joined by `after` or by a shared file are one group: one machine, one after the other,
//! so nothing has to cross between machines. For a group, the first rule that fits decides:
//! the user's choice, needs this computer, the switches, a ready machine, this computer.

use std::collections::BTreeMap;

use pa_orchestra::contract::route::HOME;
use pa_orchestra::wire::PlanPart;

const CHOSEN: &str = "Bạn chọn";
const NEEDS_HOME: &str = "Cần máy này";
const NOWHERE_ELSE: &str = "Không có máy khác đang bật";
const ALL_FULL: &str = "Đợi chỗ trống";
const ONLY_HOME: &str = "Bạn để chỉ máy nhà";
const ONLY_CLOUD: &str = "Bạn để chỉ cloud";
const ONLY_THAT: &str = "Bạn để chỉ máy đó";
const CLOUD_FIRST: &str = "Ưu tiên cloud";
const CLOUD_FULL: &str = "Cloud đã kín";
const NONE_READY: &str = "Không máy nào dùng được cho dự án này";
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
    /// It holds what this project needs; the app picks no other by itself.
    pub(super) ready: bool,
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
pub(super) fn joined(a: &PlanPart, b: &PlanPart) -> bool {
    a.after.contains(&b.job_id)
        || b.after.contains(&a.job_id)
        || a.files.iter().any(|file| b.files.contains(file))
}

/// The parts that go together, each group in plan order.
pub(super) fn groups(parts: &[PlanPart]) -> Vec<Vec<&PlanPart>> {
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

/// A machine the app may pick by itself: on, and holding what this project needs.
fn pickable(place: &Place) -> bool {
    place.machine != HOME && place.on && place.ready
}

/// The pickable machine with the most room; the first by name among equals.
fn roomiest(places: &[Place]) -> Option<&str> {
    let remote = places.iter().filter(|p| pickable(p) && p.free > 0);
    let best = remote.max_by(|a, b| a.free.cmp(&b.free).then_with(|| b.machine.cmp(&a.machine)));
    best.map(|place| place.machine.as_str())
}

/// Why there is nowhere else: no machine is on, or none of those holds what is needed.
fn no_cloud(places: &[Place]) -> &'static str {
    let on = places.iter().any(|p| p.machine != HOME && p.on);
    if on { NONE_READY } else { NOWHERE_ELSE }
}

/// Where the app puts a part nobody chose for: the cloud first, here only when it has to.
fn cloud_first(places: &[Place], home_short: bool) -> (&str, &'static str) {
    if let Some(machine) = roomiest(places) {
        return (machine, CLOUD_FIRST);
    }
    let Some(first) = places.iter().find(|p| pickable(p)) else {
        let reason = if home_short {
            WAIT_FOR_HOME
        } else {
            no_cloud(places)
        };
        return (HOME, reason);
    };
    let home = places.iter().find(|p| p.machine == HOME);
    if !home_short && home.is_some_and(|p| p.on && p.free > 0) {
        return (HOME, CLOUD_FULL);
    }
    // Every place taken: it waits for the first machine.
    let reason = if home_short { HOME_SHORT } else { ALL_FULL };
    (first.machine.as_str(), reason)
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
    match &choice.mode {
        Some(mode) => by_mode(mode, places),
        None => cloud_first(places, choice.home_short),
    }
}

/// The user's standing choice; a part that needs this computer never gets here.
fn by_mode<'a>(mode: &'a str, places: &'a [Place]) -> (&'a str, &'static str) {
    let on = |p: &&Place| p.machine != HOME && p.on;
    match mode {
        "home" => (HOME, ONLY_HOME),
        // Every machine full: it waits for the first that is on, never comes home.
        "cloud" => roomiest(places)
            .or_else(|| {
                places
                    .iter()
                    .find(|p| pickable(p))
                    .map(|p| p.machine.as_str())
            })
            .map_or_else(|| (HOME, no_cloud(places)), |machine| (machine, ONLY_CLOUD)),
        name if places.iter().filter(on).any(|p| p.machine == name) => (mode, ONLY_THAT),
        _ => (HOME, NOWHERE_ELSE),
    }
}

pub(super) fn route(parts: &[PlanPart], places: &[Place], choice: &Choice) -> Vec<Placed> {
    let mut places = places.to_vec();
    let mut answer = Vec::new();
    // Machines that already got a long build.
    let mut building: Vec<String> = Vec::new();
    for group in groups(parts) {
        let heavy = group.iter().any(|part| part.heavy);
        let mut open = places.clone();
        for place in &mut open {
            if heavy && building.contains(&place.machine) {
                place.free = 0;
            }
        }
        let (machine, reason) = decide(&group, &open, choice);
        let machine = machine.to_owned();
        let order = if group.len() > 1 { IN_ORDER } else { "" };
        if heavy && machine != HOME {
            building.push(machine.clone());
        }
        if let Some(place) = places.iter_mut().find(|p| p.machine == machine) {
            place.free = place.free.saturating_sub(1);
        }
        let why = group
            .iter()
            .map(|part| part.why.as_str())
            .find(|why| !why.is_empty());
        let why = why.filter(|_| reason == NEEDS_HOME);
        let reason = why.map_or_else(|| reason.to_owned(), |why| format!("{reason}: {why}"));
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
            why: String::new(),
            done: String::new(),
            check: String::new(),
            join: String::new(),
            app: String::new(),
            to: String::new(),
        }
    }

    fn place(machine: &str, on: bool, free: u32) -> Place {
        Place {
            machine: machine.to_owned(),
            on,
            free,
            ready: true,
        }
    }

    /// A machine that lacks something for this project.
    fn lacking(machine: &str, free: u32) -> Place {
        Place {
            ready: false,
            ..place(machine, true, free)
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
    fn one_heavy_build_on_a_computer_while_another_has_room() {
        let places = [place("danh3", true, 3), place("danh4", true, 1)];
        let heavy = |id| PlanPart {
            heavy: true,
            ..part(id)
        };
        let two = route(&[heavy("a"), heavy("b")], &places, &Choice::default());
        let machines: Vec<_> = two.iter().map(|one| one.machine.as_deref()).collect();
        assert_eq!(machines, [Some("danh3"), Some("danh4")]);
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
        let full = [place("", true, 2), place("danh3", true, 0)];
        let off = [place("", true, 3), place("danh3", false, 2)];
        let none = [place("", true, 0), place("danh3", true, 0)];
        let alone = [place("", true, 0)];
        let home_off = [place("", false, 3), place("danh3", true, 0)];
        let unready = [place("", true, 3), lacking("danh3", 2)];
        let one_ready = [
            place("", true, 3),
            lacking("danh3", 3),
            place("danh4", true, 1),
        ];
        let run_at = |machine: &str| Choice {
            run_at: Some(machine.to_owned()),
            ..Choice::default()
        };
        let usual = Choice::default;
        let table = [
            (part("a"), &all[..], run_at("danh4"), Some("danh4"), CHOSEN),
            (heavy.clone(), &all[..], run_at(""), None, CHOSEN),
            (part("a"), &off[..], run_at("danh3"), None, NOWHERE_ELSE),
            (
                part("a"),
                &unready[..],
                run_at("danh3"),
                Some("danh3"),
                CHOSEN,
            ),
            (needs, &all[..], usual(), None, NEEDS_HOME),
            (part("a"), &all[..], usual(), Some("danh3"), CLOUD_FIRST),
            (heavy.clone(), &all[..], usual(), Some("danh3"), CLOUD_FIRST),
            (
                part("a"),
                &one_ready[..],
                usual(),
                Some("danh4"),
                CLOUD_FIRST,
            ),
            (heavy.clone(), &off[..], usual(), None, NOWHERE_ELSE),
            (part("a"), &unready[..], usual(), None, NONE_READY),
            (part("a"), &full[..], usual(), None, CLOUD_FULL),
            (part("a"), &none[..], usual(), Some("danh3"), ALL_FULL),
            (part("a"), &home_off[..], usual(), Some("danh3"), ALL_FULL),
            (part("a"), &alone[..], usual(), None, NOWHERE_ELSE),
        ];
        for (row, (part, places, choice, machine, reason)) in table.into_iter().enumerate() {
            let expected = (machine.map(str::to_owned), reason.to_owned());
            assert_eq!(one(part, places, &choice), expected, "row {row}");
        }
    }

    #[test]
    fn a_part_kept_here_says_why_when_the_plan_said() {
        let needs = PlanPart {
            home: true,
            why: "cần khoá".to_owned(),
            ..part("a")
        };
        assert_eq!(
            one(needs, &[place("", true, 3)], &Choice::default()),
            (None, "Cần máy này: cần khoá".to_owned())
        );
    }

    #[test]
    fn only_a_ready_machine_is_taken_by_the_cloud_only_switch() {
        let places = [place("", true, 3), lacking("danh3", 2)];
        let cloud = Choice {
            mode: Some("cloud".to_owned()),
            ..Choice::default()
        };
        assert_eq!(
            one(part("a"), &places, &cloud),
            (None, NONE_READY.to_owned())
        );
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
        assert_eq!(answer[0].reason, format!("{CLOUD_FIRST}{IN_ORDER}"));
        assert_eq!(answer[0].machine.as_deref(), Some("danh3"));
        assert_eq!(answer[1].machine, None);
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
