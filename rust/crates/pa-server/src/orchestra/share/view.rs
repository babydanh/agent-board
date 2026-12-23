//! What a viewer of a link sees of a conductor: the work and its state. Not the user's folders,
//! accounts or machines, not what a permission would run, and nothing that looks like a secret.

use pa_orchestra::wire::{Ask, ChatBody, Job, Orchestra};

use crate::orchestra::shared::redact::redact;

fn hide(text: &mut String) {
    *text = redact(text);
}

/// The last part of a path: the rest names the user and their disk.
fn folder_name(path: &str) -> String {
    let mut parts = path.split(['/', '\\']).filter(|part| !part.is_empty());
    redact(parts.next_back().unwrap_or_default())
}

fn ask(ask: &mut Ask) {
    ask.detail = None;
    hide(&mut ask.text);
    for option in &mut ask.options {
        hide(&mut option.value);
        hide(&mut option.label);
        option.hint.iter_mut().for_each(hide);
    }
}

fn job(job: &mut Job) {
    hide(&mut job.title);
    // The last lines are its commands and their output, asked about or not.
    job.tail.clear();
    job.branch.iter_mut().for_each(hide);
    job.folder = None;
    job.ask.iter_mut().for_each(ask);
}

pub(super) fn shown(mut orchestra: Orchestra) -> Orchestra {
    hide(&mut orchestra.name);
    orchestra.folder = folder_name(&orchestra.folder);
    orchestra.error.iter_mut().for_each(hide);
    orchestra.account = None;
    orchestra.machine = None;
    orchestra.ask.iter_mut().for_each(ask);
    orchestra.jobs.iter_mut().for_each(job);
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
