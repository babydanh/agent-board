//! The desk: everything that waits for the user, whoever asks, as one list. What there is to answer
//! is read from the conductors each time; kept is only what they do not know: since when it waits,
//! what was put off, and what the user asked back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::choice;
use crate::conductor::{Conductor, place};
use crate::contract::desk::{AskedBack, Item, Kind, Page};
use crate::job::clip;
use crate::wire::{Ask, AskKind, AskOption, ChatBody, ChatItem};

const MAX_DETAIL_BYTES: usize = 8 * 1024;
const RUN: &str = "run";
const SEEN: &str = "seen";
/// The value that drops a plan.
pub(crate) const DROP: &str = "drop";

/// What the file keeps of one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    since: i64,
    #[serde(default)]
    later: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    back: Option<Back>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Back {
    at: i64,
    /// The place in the asker's talk; what came after it is news.
    mark: u64,
    text: String,
    /// As it stood: asking back ends the question of the program.
    item: Item,
    /// Asked by the program before: none of these is the question asked anew.
    before: Vec<String>,
}

/// The state beside the conductors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Desk {
    kept: BTreeMap<String, Kept>,
}

/// An item as its asker has it now, before what is kept is put to it.
fn item(one: &Conductor, project: &str, id: &str, kind: Kind, since: i64) -> Item {
    Item {
        id: format!("{}/{id}", one.id()),
        kind,
        owner: one.id().to_owned(),
        who: one.name().to_owned(),
        project: project.to_owned(),
        job_id: None,
        since,
        text: String::new(),
        detail: None,
        options: Vec::new(),
        multi: false,
        plan_id: None,
        page: None,
        asked_back: None,
        later: false,
    }
}

fn asked(one: &Conductor, project: &str, ask: &Ask, job: Option<&str>, now: i64) -> Item {
    let kind = match ask.kind {
        AskKind::Question => Kind::Question,
        AskKind::Permission => Kind::Permission,
    };
    Item {
        job_id: job.map(str::to_owned),
        text: ask.text.clone(),
        detail: ask.detail.clone(),
        options: ask.options.clone(),
        multi: ask.multi,
        ..item(one, project, &ask.id, kind, now)
    }
}

fn button(value: &str, label: &str) -> AskOption {
    AskOption {
        value: value.to_owned(),
        label: label.to_owned(),
        hint: None,
    }
}

fn text_of(item: &ChatItem) -> &str {
    match &item.body {
        ChatBody::Text { text } => text,
        _ => "",
    }
}

/// The file of an item that is a page.
pub(crate) fn page_file(item: &Item) -> Option<&str> {
    let file = item.id.rsplit_once('/').map(|(_, file)| file);
    file.filter(|_| item.kind == Kind::Page)
}

/// What one conductor or worker waits for now.
fn waiting(
    one: &Conductor,
    project: &str,
    url: &dyn Fn(&str, &str) -> String,
    now: i64,
) -> Vec<Item> {
    let mut found: Vec<Item> = one
        .open_asks()
        .map(|(ask, job)| asked(one, project, ask, job, now))
        .collect();
    let plan = one.plan_that_waits();
    if let Some(plan) = plan {
        let titles: Vec<&str> = plan.parts.iter().map(|part| part.title.as_str()).collect();
        let goal = if plan.goal.is_empty() {
            titles.join(", ")
        } else {
            plan.goal.clone()
        };
        found.push(Item {
            text: goal,
            options: vec![button(RUN, "Chạy"), button(DROP, "Bỏ")],
            plan_id: Some(plan.plan_id.clone()),
            ..item(one, project, &plan.plan_id, Kind::Plan, now)
        });
    }
    found.extend(one.pages().iter().map(|page| {
        let id = format!("page/{}/{}", page.at, page.named.file);
        Item {
            text: page.named.question.clone(),
            options: choice::inside(&page.named.question)
                .unwrap_or_else(|| vec![button(SEEN, "Đã xem, làm tiếp")]),
            page: Some(Page {
                title: page.named.title.clone(),
                url: url(one.id(), &page.named.file),
            }),
            ..item(one, project, &id, Kind::Page, page.at)
        }
    }));
    // A worker's words go to who gave it the work.
    let rests = found.is_empty() && !one.is_worker() && one.rests();
    if let Some(last) = one.words_left().filter(|_| rests)
        && let Some((asked, options)) = choice::offered(text_of(last))
    {
        found.push(Item {
            text: asked,
            detail: Some(clip(text_of(last), MAX_DETAIL_BYTES)),
            options,
            ..item(one, project, &last.id, Kind::Choice, last.at)
        });
    }
    found
}

/// Whether an item of kind `new` is the question of kind `old` asked anew.
fn takes_place(new: Kind, old: Kind) -> bool {
    let words = |kind: Kind| matches!(kind, Kind::Question | Kind::Choice);
    new == old || (words(new) && words(old))
}

impl Desk {
    /// The list as it is now, oldest first and what was put off last.
    pub(crate) fn items(
        &mut self,
        all: &[Conductor],
        url: &dyn Fn(&str, &str) -> String,
        now: i64,
    ) -> Vec<Item> {
        let name = |id: &str| all.iter().find(|one| one.id() == id).map(Conductor::name);
        let mut items: Vec<Item> = all
            .iter()
            .flat_map(|one| {
                let above = one.parent().filter(|_| one.is_worker()).and_then(name);
                let mut found = waiting(one, above.unwrap_or_else(|| one.name()), url, now);
                // Its conductor shows the same page: it is answered there.
                let giver = all
                    .iter()
                    .find(|c| one.is_worker() && one.parent() == Some(c.id()));
                let shown = |item: &Item| {
                    let file = page_file(item);
                    giver.is_some_and(|c| {
                        c.pages().iter().any(|page| Some(&*page.named.file) == file)
                    })
                };
                found.retain(|item| !shown(item));
                found
            })
            .collect();
        self.follow_backs(all, &items);
        self.kept
            .retain(|id, kept| kept.back.is_some() || items.iter().any(|item| item.id == *id));
        for item in &mut items {
            let kept = self.kept.entry(item.id.clone()).or_insert(Kept {
                since: item.since,
                later: false,
                back: None,
            });
            item.since = kept.since;
            item.later = kept.later;
            item.asked_back = kept.back.as_ref().and_then(Back::open);
        }
        let ended: Vec<Item> = self
            .kept
            .iter()
            .filter(|(id, _)| items.iter().all(|item| item.id != **id))
            .filter_map(|(_, kept)| {
                let back = kept.back.as_ref()?;
                Some(Item {
                    since: kept.since,
                    later: kept.later,
                    asked_back: back.open(),
                    ..back.item.clone()
                })
            })
            .collect();
        items.extend(ended);
        items.sort_by(|a, b| (a.later, a.since, &a.id).cmp(&(b.later, b.since, &b.id)));
        items
    }

    /// What became of the questions that were asked back.
    fn follow_backs(&mut self, all: &[Conductor], live: &[Item]) {
        self.kept.retain(|id, kept| {
            let Some(back) = &mut kept.back else {
                return true;
            };
            let Some(asker) = all.iter().find(|one| one.id() == back.item.owner) else {
                return false;
            };
            // The user went on in the talk itself.
            let own_words = usize::from(!back.text.is_empty());
            if asker.spoken_to_since(back.mark) > own_words {
                return false;
            }
            let anew = live.iter().any(|item| {
                item.owner == back.item.owner
                    && item.job_id == back.item.job_id
                    && !back.before.contains(&item.id)
                    && takes_place(item.kind, back.item.kind)
            });
            let still = live.iter().any(|item| item.id == *id);
            if anew && !still {
                return false;
            }
            let said = asker.words_left().filter(|last| place(last) >= back.mark);
            if let Some(last) = said.filter(|_| !asker.mid_turn()) {
                if still {
                    kept.back = None;
                } else {
                    // Answered in words, and nothing asked anew: the user decides with that.
                    back.item.detail = Some(clip(text_of(last), MAX_DETAIL_BYTES));
                    back.text.clear();
                    back.mark = place(last) + 1;
                }
            }
            true
        });
    }

    pub(crate) fn put_off(&mut self, id: &str, on: bool) -> bool {
        let found = self.kept.get_mut(id);
        found.map(|kept| kept.later = on).is_some()
    }

    /// The user asks back about `item`, one of `items`. What was kept of it before.
    pub(crate) fn ask_back(
        &mut self,
        item: &Item,
        items: &[Item],
        (mark, text, now): (u64, &str, i64),
    ) -> Option<Back> {
        let theirs = items.iter().filter(|one| one.owner == item.owner);
        let back = Back {
            at: now,
            mark,
            text: text.to_owned(),
            item: Item {
                asked_back: None,
                ..item.clone()
            },
            before: theirs.map(|one| one.id.clone()).collect(),
        };
        self.kept.get_mut(&item.id)?.back.replace(back)
    }

    /// The question back did not go out.
    pub(crate) fn take_back(&mut self, id: &str, before: Option<Back>) {
        if let Some(kept) = self.kept.get_mut(id) {
            kept.back = before;
        }
    }

    /// It was answered.
    pub(crate) fn forget(&mut self, id: &str) {
        self.kept.remove(id);
    }
}

impl Back {
    /// What was asked back, while the asker has not answered.
    fn open(&self) -> Option<AskedBack> {
        (!self.text.is_empty()).then(|| AskedBack {
            at: self.at,
            text: self.text.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
