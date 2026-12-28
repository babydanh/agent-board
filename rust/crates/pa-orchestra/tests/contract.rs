//! The features' types against the shared samples.
#![allow(clippy::unwrap_used)]

use std::fmt::Debug;
use std::path::PathBuf;

use pa_orchestra::contract::{
    Close, NoParams, Open, Request, Upload, accounts, changes, defaults, desk, desktop, engines,
    habit, history, library, machines, notes, route, routine, sessions, share, terminal, tidy,
    tools, trace, tree, usage, voice,
};
use pa_orchestra::wire::ServerMessage;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const FEATURES: [&str; 22] = [
    "accounts", "changes", "defaults", "desk", "desktop", "engines", "habit", "history", "library",
    "machines", "notes", "route", "routine", "sessions", "share", "terminal", "tidy", "tools",
    "trace", "tree", "usage", "voice",
];

fn sample(name: &str) -> Value {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../contract/orchestra");
    serde_json::from_slice(&std::fs::read(folder.join(name)).unwrap()).unwrap()
}

/// The type reads the sample and writes back the same: no field is missing on either side.
fn same<T: DeserializeOwned + Serialize + Debug>(sample: &Value) {
    let typed: T = serde_json::from_value(sample.clone()).unwrap();
    assert_eq!(serde_json::to_value(&typed).unwrap(), *sample);
}

/// What goes in, and what comes back: the reply of a request or the pushes of a topic.
fn exchange<P, A>(sample: &Value)
where
    P: DeserializeOwned + Serialize + Debug,
    A: DeserializeOwned + Serialize + Debug,
{
    same::<P>(&sample["params"]);
    match sample["pushes"].as_array() {
        Some(pushes) => pushes.iter().for_each(same::<A>),
        None => same::<A>(sample.get("reply").unwrap()),
    }
}

fn check(name: &str, sample: &Value) {
    match name {
        "changes.diff" => exchange::<changes::Diff, changes::DiffPage>(sample),
        "habit.ask" => exchange::<habit::Ask, ()>(sample),
        "habit.keep" => exchange::<habit::Keep, ()>(sample),
        "habit.drop" => exchange::<habit::Named, ()>(sample),
        "notes.read" => exchange::<notes::Named, notes::Notes>(sample),
        "notes.write" => exchange::<notes::Write, ()>(sample),
        "engines.list" => exchange::<NoParams, engines::Engines>(sample),
        "tools.list" => exchange::<tools::List, tools::Servers>(sample),
        "tools.choose" => exchange::<tools::Choose, ()>(sample),
        "accounts.list" => exchange::<accounts::List, accounts::Accounts>(sample),
        "accounts.choose" => exchange::<accounts::Choose, ()>(sample),
        "terminal.list" => exchange::<terminal::List, terminal::Terminals>(sample),
        "terminal.start" => exchange::<terminal::Start, terminal::Terminal>(sample),
        "terminal.input" => exchange::<terminal::Input, ()>(sample),
        "terminal.resize" => exchange::<terminal::Resize, ()>(sample),
        "terminal.end" => exchange::<terminal::Named, ()>(sample),
        "sessions.list" => exchange::<sessions::List, sessions::Sessions>(sample),
        "sessions.read" => exchange::<sessions::Read, sessions::Lines>(sample),
        "sessions.open" => exchange::<NoParams, sessions::OpenSessions>(sample),
        "sessions.move" => exchange::<sessions::Move, sessions::Taken>(sample),
        "sessions.take" => exchange::<sessions::Take, sessions::Taken>(sample),
        "history.search" => exchange::<history::Search, history::Hits>(sample),
        "history.read" => exchange::<history::Read, history::Lines>(sample),
        "machines.plan" => exchange::<machines::PlanWork, machines::Plan>(sample),
        "machines.give" => exchange::<machines::Give, ()>(sample),
        "routine.list" => exchange::<NoParams, routine::Routines>(sample),
        "routine.add" => exchange::<routine::Add, ()>(sample),
        "routine.run" | "routine.remove" => exchange::<routine::Named, ()>(sample),
        "routine.alone" => exchange::<routine::Alone, ()>(sample),
        "route.preview" => exchange::<route::Ask, route::Preview>(sample),
        "route.run" => exchange::<route::Run, ()>(sample),
        "route.settings" | "route" => exchange::<NoParams, route::Settings>(sample),
        "tree.graph" => exchange::<tree::Ask, tree::Graph>(sample),
        "tree.diff" => exchange::<tree::OfFile, tree::Diff>(sample),
        "route.move" => exchange::<route::Move, ()>(sample),
        "route.mode" => exchange::<route::Mode, ()>(sample),
        "route.allow" => exchange::<route::Allow, ()>(sample),
        "route.ready" => exchange::<route::Ready, route::Readiness>(sample),
        "route.kept" => exchange::<NoParams, route::Kept>(sample),
        "route.switch" => exchange::<route::Slot, ()>(sample),
        "route.limits" => exchange::<route::Limits, ()>(sample),
        "library.list" => exchange::<library::List, library::Items>(sample),
        "library.read" => exchange::<library::Read, library::Text>(sample),
        "voice.state" => exchange::<NoParams, voice::State>(sample),
        "voice.write" => exchange::<voice::Write, voice::Written>(sample),
        "share.start" => exchange::<share::Start, share::Share>(sample),
        "share.end" => exchange::<share::Named, ()>(sample),
        "desktop.state" => exchange::<NoParams, desktop::Desktop>(sample),
        "desktop.pickFolder" => exchange::<NoParams, desktop::Picked>(sample),
        "desktop.startWithSystem" => exchange::<desktop::StartWithSystem, ()>(sample),
        "desktop.saveImage" => exchange::<desktop::SaveImage, desktop::SavedImage>(sample),
        "changes" => exchange::<changes::Open, changes::Changes>(sample),
        "changes.totals" => exchange::<NoParams, changes::Totals>(sample),
        "usage" | "usage.refresh" => exchange::<NoParams, usage::Usage>(sample),
        "terminal" => exchange::<terminal::Named, terminal::Push>(sample),
        "machines" => exchange::<NoParams, machines::Machines>(sample),
        "machines.work" => exchange::<machines::Open, Option<machines::Work>>(sample),
        "share" => exchange::<share::Named, share::Share>(sample),
        "defaults.read" => exchange::<NoParams, defaults::Defaults>(sample),
        "defaults.write" => exchange::<defaults::Defaults, ()>(sample),
        "tidy.list" => exchange::<NoParams, tidy::List>(sample),
        "tidy.crew" => exchange::<tidy::Crew, tidy::TidiedCrew>(sample),
        "trace.list" => exchange::<trace::List, trace::Lines>(sample),
        "trace.read" => exchange::<trace::Read, trace::Output>(sample),
        "desk" => exchange::<NoParams, desk::Desk>(sample),
        "desk.answer" => exchange::<desk::Answer, ()>(sample),
        "desk.back" => exchange::<desk::Back, ()>(sample),
        "desk.later" => exchange::<desk::Later, ()>(sample),
        "tidy.sessions" => exchange::<NoParams, tidy::Quiet>(sample),
        "tidy.sleep" => exchange::<tidy::Sleep, tidy::Slept>(sample),
        "tidy.remove" => exchange::<tidy::Remove, tidy::Removed>(sample),
        other => panic!("{other} has a sample and no type"),
    }
}

#[test]
fn every_sample_of_a_feature_round_trips_and_is_its_own() {
    for feature in FEATURES {
        let file = sample(&format!("features/{feature}.json"));
        for part in ["requests", "topics"] {
            for (name, sample) in file[part].as_object().unwrap() {
                assert_eq!(name.split('.').next(), Some(feature), "{name}");
                check(name, sample);
            }
        }
    }
}

#[test]
fn frames_round_trip() {
    let frames = sample("feature-frames.json");
    same::<Request>(&frames[0]);
    // The other three leave the tag `type` to the reader of the frame.
    let untagged = |at: usize| {
        let mut frame = frames[at].clone();
        frame.as_object_mut().unwrap().remove("type");
        frame
    };
    same::<Open>(&untagged(1));
    same::<Close>(&untagged(2));
    same::<Upload>(&untagged(3));
}

#[test]
fn what_was_saved_before_the_features_still_reads() {
    same::<ServerMessage>(&json!({ "type": "snapshot", "orchestras": [{
        "id": "o1", "name": "Cáo", "folder": "C:/x", "look": 0, "state": "idle", "chat": [],
        "jobs": [{ "id": "j1", "title": "t", "after": [], "state": "done", "tail": [] }]
    }] }));
}
