//! What a viewer of a link sees of a conductor: the work and its state. Not the user's folders,
//! accounts or machines, not what a permission would run, and nothing that looks like a secret.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::path::Path;

use pa_orchestra::wire::{Ask, ChatBody, Job, Orchestra};
use regex::{Captures, Regex};

use crate::orchestra::shared::redact::{HIDDEN, redact};

/// The folders that say who the user is and where they work, with what a viewer reads instead.
struct Folders(Vec<(Option<Regex>, String)>);

impl Folders {
    fn new(home: &Path, project: &str) -> Self {
        let home = home.to_string_lossy();
        let mut folders = [
            (parts(&home), "~".to_owned()),
            (parts(project), folder_name(project)),
        ];
        // The longer first: one may hold the other. The home when they are the same.
        folders.sort_by_key(|(parts, _)| Reverse(parts.len()));
        let named = folders.into_iter().filter(|(parts, _)| parts.len() > 1);
        Self(named.map(|(parts, name)| (matcher(&parts), name)).collect())
    }

    fn hide(&self, text: &mut String) {
        for (folder, name) in &self.0 {
            // As for a secret: rather nothing than the name.
            let Some(folder) = folder else {
                HIDDEN.clone_into(text);
                return;
            };
            let shown = |found: &Captures<'_>| format!("{name}{}", &found[1]);
            if let Cow::Owned(hidden) = folder.replace_all(text, shown) {
                *text = hidden;
            }
        }
        *text = redact(text);
    }
}

fn parts(path: &str) -> Vec<&str> {
    path.split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect()
}

/// Finds a folder however it is written: either slash, doubled as in JSON, any case, `C:` also as
/// `/c` or `/mnt/c`. Not one whose name only starts the same.
fn matcher(parts: &[&str]) -> Option<Regex> {
    const SLASH: &str = r"[\\/]+";
    let (first, rest) = parts.split_first()?;
    let start = match first.strip_suffix(':') {
        Some(drive) => {
            let drive = regex::escape(drive);
            format!("(?:{drive}:|(?:{SLASH}mnt)?{SLASH}{drive})")
        }
        None => format!("{SLASH}{}", regex::escape(first)),
    };
    let rest = rest
        .iter()
        .map(|part| SLASH.to_owned() + &regex::escape(part));
    Regex::new(&format!(r"(?i){start}{}(\W|\z)", rest.collect::<String>())).ok()
}

/// The last part of a path: the rest names the user and their disk.
fn folder_name(path: &str) -> String {
    redact(parts(path).last().copied().unwrap_or_default())
}

fn ask(ask: &mut Ask, folders: &Folders) {
    let hide = |text: &mut String| folders.hide(text);
    ask.detail = None;
    hide(&mut ask.text);
    for option in &mut ask.options {
        hide(&mut option.value);
        hide(&mut option.label);
        option.hint.iter_mut().for_each(hide);
    }
}

fn job(job: &mut Job, folders: &Folders) {
    let hide = |text: &mut String| folders.hide(text);
    hide(&mut job.title);
    // The last lines are its commands and their output, asked about or not.
    job.tail.clear();
    job.branch.iter_mut().for_each(hide);
    // A branch made on a machine is named after it, and why may quote a program there.
    // It keeps that name after the job was brought home.
    let made_there = job
        .branch
        .as_deref()
        .is_some_and(|b| b.starts_with("cloud/"));
    if job.machine.is_some() || made_there {
        job.branch = None;
    }
    job.reason = None;
    job.folder = None;
    job.error = None;
    job.machine = None;
    job.consent = None;
    job.task = None;
    job.report = None;
    job.proofs = Vec::new();
    job.steps = Vec::new();
    job.waits = None;
    job.ask.iter_mut().for_each(|one| ask(one, folders));
}

pub(super) fn shown(mut orchestra: Orchestra, home: &Path) -> Orchestra {
    let folders = Folders::new(home, &orchestra.folder);
    let hide = |text: &mut String| folders.hide(text);
    hide(&mut orchestra.name);
    hide(&mut orchestra.folder);
    orchestra.folder = folder_name(&orchestra.folder);
    orchestra.error.iter_mut().for_each(hide);
    // Titles of jobs, which a viewer reads anyway.
    orchestra.knows.iter_mut().for_each(hide);
    orchestra.account = None;
    // The user's own words, not for who only looks.
    orchestra.rules = None;
    orchestra.machine = None;
    orchestra.mode = None;
    orchestra.plan = None;
    orchestra.habit = None;
    orchestra.talk.clear();
    // Its commands and their output, like those of a job.
    orchestra.steps.clear();
    // A terminal of this computer.
    orchestra.screen = false;
    orchestra.apps.clear();
    orchestra.ask.iter_mut().for_each(|one| ask(one, &folders));
    orchestra.jobs.iter_mut().for_each(|one| job(one, &folders));
    for item in &mut orchestra.chat {
        match &mut item.body {
            ChatBody::User { text } | ChatBody::Text { text } | ChatBody::Error { text } => {
                hide(text);
            }
            ChatBody::Job { .. } => {}
        }
    }
    orchestra
}
