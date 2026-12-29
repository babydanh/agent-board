//! What a conductor and its children ran, for the trace: each call from its start to its result.
//! Nothing is written here; the service hands [`Conductor::take_ran`] to [`crate::trace`].

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

use super::{Conductor, MAX_OWNERS, watch};
use crate::job::{Entry, result_text, what_of};
use crate::trace::Ran;

const CUT_OFF: &str = "(App) Chương trình dừng trước khi lệnh này xong";
/// The folder Claude Code puts the outputs in that are too long to be told.
const OUTPUTS: &str = "tool-results";

/// A call that has not come back.
#[derive(Debug)]
pub(super) struct Call {
    /// What the trace keeps it under: its start, and a count for those of the same moment.
    key: String,
    at: i64,
    /// Made by its own program, not by a child.
    pub(super) own: bool,
    job: Option<String>,
    tool: String,
    what: String,
    folder: String,
    /// It answers before it has run.
    background: bool,
}

#[derive(Debug, Default)]
pub(super) struct Traced {
    count: u64,
    /// By tool use.
    open: HashMap<String, Call>,
    ran: Vec<Ran>,
}

impl Traced {
    /// The result came: the call it is of.
    pub(super) fn take(&mut self, tool_use: &str) -> Option<Call> {
        self.open.remove(tool_use)
    }

    /// A command of its own or of a child has not come back.
    pub(super) fn runs_shell(&self) -> bool {
        self.open.values().any(Call::is_shell)
    }
}

impl Call {
    fn is_shell(&self) -> bool {
        matches!(self.tool.as_str(), "Bash" | "PowerShell")
    }

    fn ran(self, now: i64) -> Ran {
        Ran {
            at: now.max(self.at),
            ms: u64::try_from(now - self.at).unwrap_or(0),
            key: self.key,
            job: self.job,
            tool: self.tool,
            what: self.what,
            folder: self.folder,
            ..Ran::default()
        }
    }
}

impl Conductor {
    /// A call starts, of its own program or of the child at `job`. What its lines name the trace by.
    pub(super) fn trace_call(
        &mut self,
        block: &Value,
        child: Option<(&Value, Option<usize>)>,
        now: i64,
    ) -> Option<String> {
        let id = block["id"].as_str()?;
        if self.traced.open.len() >= MAX_OWNERS {
            return None;
        }
        self.traced.count += 1;
        let key = format!("{now}-{}", self.traced.count);
        let job: Option<&Entry> = child.and_then(|(_, at)| self.jobs.get(at?));
        // A child of a child is no job here; Claude Code says what it was given.
        let title = child.map(|(event, _)| {
            let said = event["task_description"].as_str().map(super::job::title_of);
            job.map(|job| job.wire.title.clone())
                .or(said.filter(|said| !said.is_empty()))
                .unwrap_or_else(|| super::NAMELESS.to_owned())
        });
        let input = &block["input"];
        let call = Call {
            key: key.clone(),
            at: now,
            own: child.is_none(),
            job: title,
            tool: block["name"].as_str().unwrap_or("?").to_owned(),
            what: what_of(input).map_or_else(|| told(input), str::to_owned),
            folder: job
                .and_then(|job| job.wire.folder.clone())
                .unwrap_or_else(|| self.folder.clone()),
            background: input["run_in_background"] == true,
        };
        self.traced.open.insert(id.to_owned(), call);
        Some(self.trace_id(&key))
    }

    fn trace_id(&self, key: &str) -> String {
        format!("{}:{key}", self.id)
    }

    /// Its result came: it goes into the trace. What the line of the result names it by.
    pub(super) fn trace_result(
        &mut self,
        call: Call,
        event: &Value,
        block: &Value,
        now: i64,
    ) -> String {
        let id = self.trace_id(&call.key);
        // Said of the message as a whole.
        let alone = Self::blocks(event).len() == 1;
        let more = if alone {
            &event["tool_use_result"]
        } else {
            &Value::Null
        };
        let failed = block["is_error"] == true;
        let said = result_text(&block["content"]);
        let shell = call.is_shell();
        let runs_on = call.background || more["backgroundTaskId"].is_string();
        let cut_off = more["interrupted"] == true;
        let exit = match (shell && !runs_on && !cut_off, failed) {
            (false, _) => None,
            (true, false) => Some(0),
            (true, true) => exit_code(&said),
        };
        let file = more["persistedOutputPath"].as_str().map(PathBuf::from);
        let file = file.filter(|file| shell && is_output(file));
        // In the place of a long output only its start is told, with where the rest is.
        let output = match more["stdout"].as_str().filter(|_| file.is_some()) {
            Some(stdout) => stdout.to_owned(),
            None => said,
        };
        self.traced.ran.push(Ran {
            exit,
            failed,
            output,
            file,
            ..call.ran(now)
        });
        id
    }

    /// The program is gone: what it was running has no result any more.
    pub(super) fn trace_cut_off(&mut self, now: i64) {
        let traced = &mut self.traced;
        let mut open: Vec<Call> = traced.open.drain().map(|(_, call)| call).collect();
        open.sort_by_key(|call| call.at);
        traced.ran.extend(open.into_iter().map(|call| Ran {
            // Nobody answered yet: that is no command that went wrong.
            failed: call.tool != "AskUserQuestion",
            output: CUT_OFF.to_owned(),
            ..call.ran(now)
        }));
    }

    /// What ended since the last time, to be written.
    #[must_use]
    pub fn take_ran(&mut self) -> Vec<Ran> {
        std::mem::take(&mut self.traced.ran)
    }
}

/// The questions a tool asks, or else the whole input of a tool that says nothing known.
fn told(input: &Value) -> String {
    let asked: Vec<&str> = input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|one| one["question"].as_str())
        .collect();
    if !asked.is_empty() {
        return asked.join("\n");
    }
    let empty = input.is_null() || input.as_object().is_some_and(serde_json::Map::is_empty);
    if empty {
        String::new()
    } else {
        input.to_string()
    }
}

/// Only a file Claude Code itself wrote is read in the place of an output.
fn is_output(file: &std::path::Path) -> bool {
    let folder = file.parent().and_then(|folder| folder.file_name());
    file.is_absolute() && folder.is_some_and(|name| name == OUTPUTS)
}

/// Claude Code says it before the output of a failed command, omp after it.
fn exit_code(said: &str) -> Option<i32> {
    let last = said.trim_end().lines().next_back()?;
    let after = last.strip_prefix("Command exited with code ");
    let code = watch::exit_code(said).or_else(|| after?.trim().parse().ok());
    code.and_then(|code| i32::try_from(code).ok())
}
