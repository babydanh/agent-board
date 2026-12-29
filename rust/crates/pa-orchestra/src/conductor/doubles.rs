//! A part given a second time while the first one is open: one of the two runs, not both.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::Conductor;
use super::assign::LOST_BEFORE;
use crate::job::{self, Entry};
use crate::plan;
use crate::wire::{JobState, Plan};

const TWICE: &str = "(App) Kế hoạch vừa rồi có phần trùng với phần đang mở:";
/// The dropped parts it remembers another one stands for.
const MAX_STOOD_IN: usize = 200;

/// A part of the last plan and the open one with the same title or task.
#[derive(Debug, Clone)]
struct Twice {
    new: String,
    open: String,
    title: String,
}

/// The parts given twice, and what became of them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Doubles {
    /// Parts given a second time, each with the open one it waits for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pairs: Vec<(String, String)>,
    /// Parts that were dropped or left, each with the one that stands for it now; oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stood_in: Vec<(String, String)>,
    /// The parts of the last plan with those they take the place of, once it runs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) instead: Vec<(String, Vec<String>)>,
    /// Parts of an earlier plan that a later one waits for, as the one whose place it took did.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tied: Vec<String>,
    /// The parts of the last plan that are open already, until the conductor is told so.
    #[serde(skip)]
    twice: Vec<Twice>,
    /// The open jobs it was told so of, with the new title, and whether the job had begun then.
    #[serde(skip)]
    said: HashMap<String, bool>,
}

fn plain(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// Under way, waiting for an answer, or cut off in it: it has work of its own.
fn began(job: &Entry) -> bool {
    job.wire.state != JobState::Wait || job.wire.started_at.is_some() || job.resuming
}

fn lost(job: &Entry) -> bool {
    matches!(job.wire.state, JobState::Failed | JobState::Stopped)
}

impl Conductor {
    fn entry(&self, id: &str) -> Option<&Entry> {
        self.jobs.iter().find(|job| job.wire.id == id)
    }

    fn waits_for_press(&self, id: &str) -> bool {
        let plan = self.consent.pending();
        plan.is_some_and(|plan| plan.parts.iter().any(|part| part.job_id == id))
    }

    /// Which of these parts are open already, given to someone below or elsewhere: the plan's name
    /// of each, with the open job. Only the very same title or task counts.
    pub(super) fn planned_twice(&self, planned: &[plan::Entry]) -> Vec<(String, String, String)> {
        let task_of = |job: &Entry| {
            let whole = self.terms.get(&job.wire.id).map(|terms| terms.task.clone());
            let whole = whole.filter(|task| !task.is_empty());
            let said = whole.or_else(|| job.wire.task.clone());
            plain(&said.unwrap_or_else(|| job.wire.title.clone()))
        };
        let open: Vec<_> = self.jobs.iter().filter(|job| job.is_away()).collect();
        let twice = planned.iter().flat_map(|part| {
            let (title, task) = (plain(&job::title_of(&part.title)), plain(&part.task));
            let same = open.iter().filter(move |job| {
                plain(&job.wire.title) == title || (!task.is_empty() && task_of(job) == task)
            });
            same.map(|job| (part.id.clone(), job.wire.id.clone(), job.wire.title.clone()))
        });
        twice.collect()
    }

    /// Keeps which new jobs are open already: (new, open, title). One it was told of and planned
    /// again is meant: it is left out.
    pub(super) fn keep_twice(&mut self, found: impl Iterator<Item = (String, String, String)>) {
        self.doubles.twice.clear();
        for (new, open, title) in found {
            if self.doubles.said.get(&self.said_as(&new, &open)) == Some(&true) {
                continue;
            }
            self.doubles.pairs.push((new.clone(), open.clone()));
            self.doubles.twice.push(Twice { new, open, title });
        }
    }

    fn said_as(&self, new: &str, open: &str) -> String {
        let title = self.entry(new).map(|job| plain(&job.wire.title));
        format!("{open}\n{}", title.unwrap_or_default())
    }

    /// Which parts of its last plan are open already, and what becomes of them. Each is said once,
    /// and once more when the open one has begun since.
    pub(super) fn twice_words(&mut self) -> Option<String> {
        let mut lines = Vec::new();
        for Twice { new, open, title } in std::mem::take(&mut self.doubles.twice) {
            let old = self.entry(&open);
            // Over by itself meanwhile: nothing holds the new one.
            if old.is_some_and(Entry::over) || self.entry(&new).is_none() {
                continue;
            }
            let runs = old.is_some_and(began);
            // One that only waited because it was a double itself is no news.
            let held = self.doubles.pairs.iter().any(|(double, _)| *double == open);
            let said = self.said_as(&new, &open);
            let known = self.doubles.said.get(&said).copied();
            if held || known == Some(true) || (known.is_some() && !runs) {
                continue;
            }
            self.doubles.said.insert(said, runs);
            let same = format!("- phần mới {new} trùng với phần {open} \"{title}\"");
            lines.push(if !runs {
                format!("{same} chưa bắt đầu: khi kế hoạch chạy, app cho phần mới thay phần đó.")
            } else if self.waits_for_press(&new) {
                format!(
                    "{same} đang mở nên sẽ không bắt đầu khi phần đó còn mở. Chọn một: giữ phần \
                     cũ thì in lại kế hoạch không có phần mới; giữ phần mới thì dừng phần cũ bằng \
                     drop_work với mã {open}; cố ý làm cả hai thì in lại kế hoạch y vậy."
                )
            } else {
                // Printed again whole, its other parts would be given twice as well.
                format!(
                    "{same} đang mở nên chưa bắt đầu. Chọn một: dừng phần mới bằng drop_work với \
                     mã {new}, hoặc dừng phần cũ bằng drop_work với mã {open}; phần nối sau tự \
                     chuyển sang phần còn lại. Đừng in lại cả kế hoạch; cố ý làm cả hai thì in \
                     một kế hoạch chỉ có phần này, đúng tên này."
                )
            });
        }
        (!lines.is_empty()).then(|| format!("{TWICE}\n{}", lines.join("\n")))
    }

    /// The open part this one was given a second time for: it does not start before that is over.
    #[must_use]
    pub fn doubled(&self, job: &str) -> Option<String> {
        self.entry(job)
            .filter(|job| job.wire.state == JobState::Wait)?;
        let mut pairs = self.doubles.pairs.iter().filter(|(new, _)| new == job);
        let open = pairs.find(|(_, open)| self.entry(open).is_some_and(|job| !job.over()))?;
        Some(open.1.clone())
    }

    /// The open part one of these, which it is about to start itself, was given twice for.
    pub(super) fn starts_double(&self, titles: &[String]) -> Option<String> {
        let mut own = self.jobs.iter().filter(|job| {
            titles.contains(&job.wire.title)
                && !job.is_away()
                && !self.waits_for_press(&job.wire.id)
        });
        own.find_map(|job| self.doubled(&job.wire.id))
    }

    /// The part that stands for one that was dropped or left the list; `None` for one that is still
    /// wanted itself.
    #[must_use]
    pub fn stands_for(&self, job: &str) -> Option<String> {
        let mut at = job;
        // Each step is to a later entry: it ends.
        let mut from = 0;
        while self.entry(at).is_none_or(lost) {
            let mut later = self.doubles.stood_in.iter().enumerate().skip(from);
            let Some((step, (_, next))) = later.find(|(_, (old, _))| old == at) else {
                break;
            };
            (at, from) = (next, step + 1);
        }
        (at != job).then(|| at.to_owned())
    }

    /// What a session elsewhere with these jobs waits for now, of what it was sent off to wait for.
    #[must_use]
    pub fn waits_now(&self, jobs: &[String], waits: &[String]) -> Vec<String> {
        let stands = |id: &String| self.stands_for(id).unwrap_or_else(|| id.clone());
        let moved = |id: &&String| {
            self.doubles.tied.contains(id) || self.doubles.stood_in.iter().any(|(_, to)| to == *id)
        };
        let own = self.jobs.iter().filter(|job| jobs.contains(&job.wire.id));
        let after = own.flat_map(|job| &job.wire.after).filter(moved);
        let mut now: Vec<String> = Vec::new();
        for id in waits.iter().map(stands).chain(after.cloned()) {
            if !jobs.contains(&id) && !now.contains(&id) {
                now.push(id);
            }
        }
        now
    }

    /// `new` stands for `old` from now on: what waited for that one waits for this one.
    pub(super) fn relink(&mut self, old: &str, new: &str) {
        // Where the new one waits for it already, the order was turned round: that one goes first.
        let ids = self.jobs.iter().map(|job| job.wire.id.clone());
        let first: Vec<String> = ids.filter(|id| self.comes_after(new, id)).collect();
        for job in &mut self.jobs {
            let turned = first.contains(&job.wire.id);
            let after = &mut job.wire.after;
            if !after.iter().any(|id| id == old) {
                continue;
            }
            let mut left: Vec<String> = Vec::new();
            for id in after.drain(..) {
                if id == old && turned {
                    continue;
                }
                let id = if id == old { new.to_owned() } else { id };
                if !left.contains(&id) {
                    left.push(id);
                }
            }
            *after = left;
        }
        for (_, open) in &mut self.doubles.pairs {
            if open == old {
                new.clone_into(open);
            }
        }
        self.doubles
            .pairs
            .retain(|(double, open)| double != open && double != old);
        self.doubles.stood_in.push((old.to_owned(), new.to_owned()));
        let over = self.doubles.stood_in.len().saturating_sub(MAX_STOOD_IN);
        self.doubles.stood_in.drain(..over);
    }

    /// Once one of a part given twice is over or dropped: what followed it follows the other one.
    pub(super) fn settle_doubles(&mut self) {
        let mut moved = false;
        for pair in self.doubles.pairs.clone() {
            let (new, open) = (&pair.0, &pair.1);
            if !self.doubles.pairs.contains(&pair) {
                continue;
            }
            let (Some(double), Some(first)) = (self.entry(new), self.entry(open)) else {
                self.doubles.pairs.retain(|one| *one != pair);
                continue;
            };
            if !(double.over() || first.over()) {
                continue;
            }
            let (dropped, gone) = (lost(double), lost(first));
            self.doubles.pairs.retain(|one| *one != pair);
            if dropped != gone {
                let (old, stays) = if dropped { (new, open) } else { (open, new) };
                self.relink(old, stays);
                moved = true;
            }
        }
        if moved {
            self.come_home();
        }
    }

    /// The plan runs: what its parts stand in for leaves, unless it is at work or done, and what
    /// waited for it waits for the new part. A worker that has it is told by the service.
    pub(super) fn take_places(&mut self) {
        let mut gone: Vec<String> = Vec::new();
        let mut turns: Vec<(String, String)> = Vec::new();
        for (new, mut old) in std::mem::take(&mut self.doubles.instead) {
            old.retain(|id| {
                let leaves = |job: &Entry| job.wire.state == JobState::Wait || lost(job);
                *id != new && self.entry(id).is_some_and(leaves)
            });
            // Given twice: one that never started leaves for the new one.
            let doubles = self
                .doubles
                .pairs
                .iter()
                .filter(|(double, _)| *double == new);
            let idle = doubles.filter(|(_, open)| self.entry(open).is_some_and(|job| !began(job)));
            old.extend(idle.map(|(_, open)| open.clone()));
            for one in &old {
                self.relink(one, &new);
                turns.push((one.clone(), new.clone()));
            }
            gone.extend(old);
        }
        for (old, new) in turns {
            self.takes_turn(&old, &new);
        }
        if !gone.is_empty() {
            self.keep_jobs(|job| !gone.contains(&job.wire.id));
            self.changed();
        }
    }

    /// `new` waits for what `old` still waited for, unless that waits for `new` itself.
    fn takes_turn(&mut self, old: &str, new: &str) {
        let before = self.entry(old).map(|job| job.wire.after.clone());
        for id in before.unwrap_or_default() {
            let open = self.entry(&id).is_some_and(|job| !job.over());
            if !open || id == new || self.comes_after(&id, new) {
                continue;
            }
            let job = self.jobs.iter_mut().find(|job| job.wire.id == new);
            if let Some(job) = job.filter(|job| !job.wire.after.contains(&id)) {
                job.wire.after.push(id.clone());
                self.tie(id);
            }
        }
    }

    fn tie(&mut self, id: String) {
        let listed: Vec<String> = self.jobs.iter().map(|job| job.wire.id.clone()).collect();
        self.doubles.tied.retain(|one| listed.contains(one));
        self.doubles.tied.push(id);
    }

    /// Whether `job` waits for `first`, through however many others.
    fn comes_after(&self, job: &str, first: &str) -> bool {
        let mut seen: Vec<&str> = Vec::new();
        let mut next = vec![job];
        while let Some(id) = next.pop() {
            if id == first {
                return true;
            }
            if !seen.contains(&id) {
                seen.push(id);
                let after = self.entry(id).into_iter().flat_map(|one| &one.wire.after);
                next.extend(after.map(String::as_str));
            }
        }
        false
    }

    /// The parts of earlier plans that wait for one of `going`, parts of the plan nobody pressed:
    /// each with the titles of those.
    pub(super) fn followers(&self, going: &[String]) -> Vec<(String, Vec<String>)> {
        let waits =
            |job: &&Entry| job.wire.state == JobState::Wait && !self.waits_for_press(&job.wire.id);
        let theirs = self.jobs.iter().filter(waits).filter_map(|job| {
            let before = job.wire.after.iter().filter(|id| going.contains(id));
            let titles = before.filter_map(|id| Some(plain(&self.entry(id)?.wire.title)));
            let titles: Vec<String> = titles.collect();
            (!titles.is_empty()).then(|| (job.wire.id.clone(), titles))
        });
        theirs.collect()
    }

    /// The plan `followers` waited for is gone: each follows the parts of those titles among `new`,
    /// or is lost, as what stood before it is.
    pub(super) fn follow_on(
        &mut self,
        followers: Vec<(String, Vec<String>)>,
        new: &[String],
        now: i64,
    ) {
        for (id, titles) in followers {
            let named = |title: &String| {
                let mut new = new.iter();
                new.find(|one| {
                    self.entry(one)
                        .is_some_and(|job| plain(&job.wire.title) == *title)
                })
                .cloned()
            };
            // One of them missing is enough: it would start on half of what it needs.
            let next: Option<Vec<String>> = titles.iter().map(named).collect();
            for one in next.iter().flatten() {
                self.tie(one.clone());
            }
            let Some(job) = self.jobs.iter_mut().find(|job| job.wire.id == id) else {
                continue;
            };
            if let Some(next) = next {
                job.wire.after.extend(next);
                continue;
            }
            job.end(JobState::Stopped, now);
            let words = format!("Phần \"{}\": {LOST_BEFORE}.", job.wire.title);
            self.news.add(words, now);
        }
    }

    /// No machine can read work done here: what now follows a part of this computer, and was to
    /// start elsewhere, comes home to its worker.
    pub(super) fn come_home(&mut self) {
        let moved = self.doubles.stood_in.iter().map(|(_, to)| to);
        let mut at_home: Vec<String> = moved.chain(&self.doubles.tied).cloned().collect();
        while let Some(id) = at_home.pop() {
            let here = |job: &Entry| job.wire.machine.is_none() && job.wire.to.is_some();
            if !self.entry(&id).is_some_and(here) {
                continue;
            }
            for job in &mut self.jobs {
                if job.wire.machine.is_none() || began(job) || !job.wire.after.contains(&id) {
                    continue;
                }
                let Some(worker) = self.away.remove(&job.wire.id) else {
                    continue;
                };
                job.wire.to = Some(worker);
                job.wire.machine = None;
                job.wire.consent = None;
                job.wire.reason = None;
                at_home.push(job.wire.id.clone());
            }
        }
    }

    /// What the press says of the parts of `plan` that do not start yet.
    pub(super) fn doubles_of(&mut self, plan: &Plan) -> String {
        let mut words = String::new();
        for part in &plan.parts {
            let Some(open) = self.doubled(&part.job_id) else {
                continue;
            };
            let id = &part.job_id;
            for one in [
                " Phần ",
                id,
                " chưa bắt đầu: trùng với phần ",
                &open,
                " đang mở.",
            ] {
                words += one;
            }
            // It may have begun after the plan was printed.
            let known = self.doubles.said.get(&self.said_as(id, &open)).copied();
            if known == Some(false) {
                self.doubles.twice.push(Twice {
                    new: id.clone(),
                    title: part.title.clone(),
                    open,
                });
            }
        }
        words
    }
}

#[cfg(test)]
mod tests {
    use std::slice::from_ref;

    use serde_json::{Value, json};

    use crate::conductor::assign::{Terms, share_waits};
    use crate::conductor::{Conductor, Effect, RemoteUpdate};
    use crate::wire::{Job, JobState};

    fn feed(c: &mut Conductor, event: &Value, now: i64) -> String {
        let generation = c.generation;
        written(&c.line(generation, event.to_string().as_bytes(), now))
    }

    fn written(effects: &[Effect]) -> String {
        let lines = effects.iter().filter_map(|effect| match effect {
            Effect::Write { line, .. } => Some(line.clone()),
            _ => None,
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// A project with `Quét` given to w1, and `Gộp` that follows it.
    fn project(old: &Value) -> Conductor {
        let mut c = Conductor::new("o1", "Web", "/tmp/o1", 0);
        c.set_parent("o0");
        let mut saved = serde_json::to_value(c.saved()).unwrap();
        let mut first = json!({ "id": "j900", "title": "Quét", "after": [], "tail": [] });
        for (key, value) in old.as_object().unwrap() {
            first[key] = value.clone();
        }
        saved["jobs"] = json!([first, { "id": "j901", "title": "Gộp", "after": ["j900"],
            "state": "wait", "tail": [], "to": "w3" }]);
        let mut c = Conductor::restore(serde_json::from_value(saved).unwrap());
        c.set_parent("o0");
        c
    }

    fn at_home() -> Value {
        json!({ "state": "run", "to": "w1", "startedAt": 1 })
    }

    fn on_a_machine() -> Value {
        json!({ "state": "run", "machine": "danh3", "startedAt": 1 })
    }

    fn not_started() -> Value {
        json!({ "state": "wait", "to": "w1" })
    }

    /// Prints a plan of `Quét` and `Báo`, which follows it; answers what it is told at the end of
    /// the turn.
    fn prints(c: &mut Conductor, now: i64) -> String {
        prints_of(c, &[("Quét", &[]), ("Báo", &["Quét"])], now)
    }

    /// The same for a plan of these titles, each with those it comes after.
    fn prints_of(c: &mut Conductor, parts: &[(&str, &[&str])], now: i64) -> String {
        if c.process.is_none() {
            c.send("Làm", None, now).unwrap();
        }
        let part = |(title, after): &(&str, &[&str])| {
            json!({ "id": title, "title": title, "after": after, "to": "App", "task": title,
                "done": "chạy được", "check": "không" })
        };
        let plan = Value::from(parts.iter().map(part).collect::<Vec<_>>());
        let text = format!("```plan\n{plan}\n```");
        let said = json!({ "type": "assistant", "parent_tool_use_id": null,
            "message": { "content": [{ "type": "text", "text": text }] } });
        feed(c, &said, now);
        let over = json!({ "type": "result", "subtype": "success", "is_error": false,
            "result": "ok" });
        feed(c, &over, now)
    }

    /// The press, as the service does it; `machine` is where both parts go. Answers their jobs.
    fn press(c: &mut Conductor, machine: &str, now: i64) -> [String; 2] {
        let plan = c.view().plan.unwrap();
        let ids = [plan.parts[0].job_id.clone(), plan.parts[1].job_id.clone()];
        for id in &ids {
            if machine.is_empty() {
                c.set_below(id, "w2", &[], Terms::default());
            } else {
                c.set_away(id, "w2", &[], Terms::default());
            }
        }
        let place = |id: &String| (id.clone(), machine.to_owned(), String::new());
        let remote: Vec<_> = ids.iter().map(place).collect();
        c.approve(&plan.plan_id, &remote, now).unwrap();
        ids
    }

    fn job(c: &Conductor, id: &str) -> Option<Job> {
        c.view().jobs.into_iter().find(|job| job.id == id)
    }

    fn why(c: &mut Conductor, id: &str) -> String {
        share_waits(std::slice::from_mut(c));
        job(c, id).and_then(|job| job.waits).unwrap_or_default()
    }

    fn due(c: &Conductor) -> Vec<String> {
        c.due_below().into_iter().map(|due| due.work.job).collect()
    }

    /// TC-REUSE-07
    #[test]
    fn a_part_given_twice_waits_while_the_first_is_open() {
        for (old, machine) in [
            (at_home(), ""),
            (at_home(), "danh3"),
            (on_a_machine(), ""),
            (on_a_machine(), "danh4"),
        ] {
            let mut c = project(&old);
            let told = prints(&mut c, 2);
            assert!(told.contains("j900"), "told at once: {told}");
            let [new, _] = press(&mut c, machine, 3);
            // It holds over a restart too.
            let saved = serde_json::to_string(&c.saved()).unwrap();
            let mut c = Conductor::restore(serde_json::from_str(&saved).unwrap());
            c.set_parent("o0");
            assert_eq!(due(&c), [""; 0], "{old} {machine}");
            assert!(c.doubled(&new).is_some());
            let why = why(&mut c, &new);
            assert!(why.contains("trùng với phần j900 đang mở"), "{why}");
            assert_eq!(c.doubled("j900"), None, "the first one goes on");
        }
    }

    /// TC-REUSE-07
    #[test]
    fn a_part_given_twice_takes_the_place_of_one_that_never_started() {
        let mut c = project(&not_started());
        let told = prints(&mut c, 2);
        assert!(told.contains("j900"), "{told}");
        let [new, _] = press(&mut c, "", 3);
        assert_eq!(job(&c, "j900"), None);
        assert_eq!(c.stands_for("j900"), Some(new.clone()));
        assert_eq!(job(&c, "j901").unwrap().after, from_ref(&new));
        assert_eq!(due(&c), [new]);
        // One that ran before, and only waits to go on, has work of its own.
        let mut ran = not_started();
        ran["startedAt"] = json!(1);
        let mut c = project(&ran);
        prints(&mut c, 2);
        let [new, _] = press(&mut c, "", 3);
        assert!(job(&c, "j900").is_some());
        assert!(c.doubled(&new).is_some());
    }

    /// TC-REUSE-07: whichever of the two is dropped, what followed it follows the other.
    #[test]
    fn what_followed_the_dropped_one_follows_the_other() {
        let mut c = project(&at_home());
        prints(&mut c, 2);
        let [new, next] = press(&mut c, "", 3);
        c.drop_own(&new, 4).unwrap();
        assert_eq!(job(&c, &next).unwrap().after, ["j900"]);
        assert!(!c.give_up_after(5), "nothing is lost");
        assert_eq!(due(&c), [""; 0], "the first one still runs");

        let mut c = project(&at_home());
        prints(&mut c, 2);
        let [new, next] = press(&mut c, "", 3);
        c.drop_own("j900", 4).unwrap();
        assert_eq!(job(&c, "j901").unwrap().after, from_ref(&new));
        assert_eq!(job(&c, &next).unwrap().after, from_ref(&new));
        assert!(!c.give_up_after(5), "nothing is lost");
        assert_eq!(due(&c), [new]);
    }

    /// TC-REUSE-07: no machine can read work done here: what follows it comes home as well.
    #[test]
    fn what_followed_on_a_machine_comes_home_with_the_one_that_stays() {
        let mut c = project(&at_home());
        prints(&mut c, 2);
        let [new, next] = press(&mut c, "danh4", 3);
        c.drop_own(&new, 4).unwrap();
        let after = job(&c, &next).unwrap();
        assert_eq!((after.machine, after.to.as_deref()), (None, Some("w2")));
        assert_eq!(after.after, ["j900"]);

        // The user takes the second one out of the plan before the press.
        let mut c = project(&at_home());
        prints(&mut c, 2);
        let plan = c.view().plan.unwrap();
        c.drop_part(&plan.plan_id, &plan.parts[0].job_id, 3)
            .unwrap();
        let next = plan.parts[1].job_id.clone();
        c.set_away(&next, "w2", &[], Terms::default());
        let place = (next.clone(), "danh4".to_owned(), String::new());
        c.approve(&plan.plan_id, &[place], 4).unwrap();
        let after = job(&c, &next).unwrap();
        assert_eq!(
            (after.machine, after.after),
            (None, vec!["j900".to_owned()])
        );
    }

    /// TC-REUSE-07
    #[test]
    fn printed_again_after_it_was_told_both_run() {
        // Before the press.
        let mut c = project(&at_home());
        assert!(prints(&mut c, 2).contains("j900"));
        assert_eq!(prints(&mut c, 3), "");
        let [new, _] = press(&mut c, "", 4);
        assert_eq!((c.doubled(&new), due(&c)), (None, vec![new]));

        // After it: the one that waited leaves for the one that is meant.
        let mut c = project(&at_home());
        prints(&mut c, 2);
        let [held, _] = press(&mut c, "", 3);
        prints(&mut c, 4);
        let [new, _] = press(&mut c, "", 5);
        assert_eq!(job(&c, &held), None);
        assert_eq!((c.doubled(&new), due(&c)), (None, vec![new]));
        assert!(job(&c, "j900").is_some());
    }

    /// TC-REUSE-07: it began between the plan and the press.
    #[test]
    fn a_first_part_that_began_before_the_press_goes_on() {
        let mut c = project(&not_started());
        prints(&mut c, 2);
        c.started_below("j900", None, 3);
        let [new, _] = press(&mut c, "", 4);
        assert!(job(&c, "j900").is_some());
        assert!(c.doubled(&new).is_some());
    }

    /// TC-REUSE-07: the first one is done, or went wrong: nothing holds the second one.
    #[test]
    fn a_part_given_twice_starts_when_the_first_is_over() {
        for (state, moved) in [(JobState::Done, false), (JobState::Failed, true)] {
            let mut c = project(&on_a_machine());
            prints(&mut c, 2);
            let [new, _] = press(&mut c, "", 3);
            let seen = RemoteUpdate {
                job_ids: vec!["j900".to_owned()],
                machine: "danh3".to_owned(),
                state,
                reason: None,
                branch: None,
                consent: None,
                lines: Vec::new(),
                changes: None,
                silent: false,
                proofs: Vec::new(),
            };
            c.remote(&seen, 4);
            assert_eq!(c.doubled(&new), None);
            assert!(due(&c).contains(&new), "{state:?}");
            let after = job(&c, "j901").map(|job| job.after);
            assert_eq!(
                after,
                Some(vec![if moved { new } else { "j900".to_owned() }])
            );
        }
    }

    /// TC-REUSE-07: told to stop the first one, the project does so before the press.
    #[test]
    fn the_first_dropped_before_the_press_leaves_what_followed_to_the_second() {
        let fresh = || {
            let mut c = project(&at_home());
            prints(&mut c, 2);
            let plan = c.view().plan.unwrap();
            c.drop_own("j900", 3).unwrap();
            (c, plan)
        };
        let (mut c, plan) = fresh();
        assert!(!c.give_up_after(4), "nothing is lost");
        let new = &plan.parts[0].job_id;
        assert_eq!(job(&c, "j901").unwrap().after, from_ref(new));
        assert_eq!(due(&c), [""; 0], "not before the press");
        assert_eq!(press(&mut c, "", 5)[0], *new);
        assert_eq!(due(&c), from_ref(new));

        // The user wants no plan: what followed is lost, and does not start by itself.
        let (mut c, plan) = fresh();
        c.drop_plan(&plan.plan_id, 4).unwrap();
        assert!(c.give_up_after(5));
        assert_eq!(job(&c, "j901").unwrap().state, JobState::Stopped);
        let (mut c, plan) = fresh();
        c.drop_part(&plan.plan_id, &plan.parts[0].job_id, 4)
            .unwrap();
        assert_eq!(job(&c, "j901").unwrap().state, JobState::Stopped);

        // Another plan: it follows the same part there, or is lost with it.
        let (mut c, _) = fresh();
        prints(&mut c, 4);
        let new = c.view().plan.unwrap().parts[0].job_id.clone();
        assert_eq!(job(&c, "j901").unwrap().after, [new]);
        let (mut c, _) = fresh();
        prints_of(&mut c, &[("Khác", &[])], 4);
        assert_eq!(job(&c, "j901").unwrap().state, JobState::Stopped);
    }

    /// TC-REUSE-07: the one that takes a place waits for what the other one waited for.
    #[test]
    fn a_part_that_takes_a_place_keeps_its_turn() {
        let mut c = project(&at_home());
        prints_of(&mut c, &[("Gộp", &[]), ("Báo", &["Gộp"])], 2);
        let [new, _] = press(&mut c, "", 3);
        assert_eq!(job(&c, "j901"), None);
        assert_eq!(job(&c, &new).unwrap().after, ["j900"]);
        assert_eq!(due(&c), [""; 0]);
        // Both given again, and the other way round: no two wait for each other.
        let mut c = project(&not_started());
        prints_of(&mut c, &[("Gộp", &[]), ("Quét", &["Gộp"])], 2);
        let [new, _] = press(&mut c, "", 3);
        assert_eq!(due(&c), [new]);
    }

    /// TC-REUSE-07: by its id one is dropped, not every part of its title.
    #[test]
    fn dropping_the_first_leaves_the_second_in_the_plan() {
        let mut ran = not_started();
        ran["startedAt"] = json!(1);
        let mut c = project(&ran);
        prints(&mut c, 2);
        c.drop_own("j900", 3).unwrap();
        assert_eq!(c.view().plan.unwrap().parts.len(), 2);
    }

    /// TC-REUSE-07: closed and opened again before the press.
    #[test]
    fn a_place_is_taken_after_a_restart_too() {
        let mut c = project(&not_started());
        prints(&mut c, 2);
        let saved = serde_json::to_string(&c.saved()).unwrap();
        let mut c = Conductor::restore(serde_json::from_str(&saved).unwrap());
        c.set_parent("o0");
        let [new, _] = press(&mut c, "", 3);
        assert_eq!(job(&c, "j900"), None);
        assert_eq!(due(&c), [new]);
    }

    /// TC-REUSE-07: the plan turns the order round and loses a part before the press.
    #[test]
    fn no_two_parts_wait_for_each_other() {
        let mut c = project(&not_started());
        prints_of(&mut c, &[("Gộp", &[]), ("Quét", &["Gộp"])], 2);
        let plan = c.view().plan.unwrap();
        c.drop_part(&plan.plan_id, &plan.parts[0].job_id, 3)
            .unwrap();
        c.set_below(&plan.parts[1].job_id, "w2", &[], Terms::default());
        c.approve(&plan.plan_id, &[], 4).unwrap();
        assert_eq!(due(&c), ["j901"]);
    }

    /// TC-REUSE-07: one that waited for two parts of a plan waits for both in the next one.
    #[test]
    fn what_followed_two_parts_follows_both_again() {
        let fresh = || {
            let mut saved = serde_json::to_value(project(&at_home()).saved()).unwrap();
            let mut other = saved["jobs"][0].clone();
            other["id"] = json!("j899");
            other["title"] = json!("Báo");
            saved["jobs"][1]["after"] = json!(["j900", "j899"]);
            saved["jobs"].as_array_mut().unwrap().push(other);
            let mut c = Conductor::restore(serde_json::from_value(saved).unwrap());
            c.set_parent("o0");
            prints(&mut c, 2);
            c.drop_own("j900", 3).unwrap();
            c.drop_own("j899", 3).unwrap();
            c
        };
        let mut c = fresh();
        prints(&mut c, 4);
        let parts = c.view().plan.unwrap().parts;
        let new: Vec<String> = parts.into_iter().map(|part| part.job_id).collect();
        assert_eq!(job(&c, "j901").unwrap().after, new);
        let mut c = fresh();
        prints_of(&mut c, &[("Quét", &[])], 4);
        assert_eq!(job(&c, "j901").unwrap().state, JobState::Stopped);
    }
}
