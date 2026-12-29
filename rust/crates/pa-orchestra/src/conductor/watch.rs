//! What the app sees for itself while work from above runs: the check and its exit code, and the
//! points where it stops letting things through and asks the user.

use std::path::Path;

use serde_json::Value;

use super::Conductor;
use crate::job::{clip, result_text};
use crate::redact::redact;
use crate::wire::Proof;

/// Failed runs of the check before the user is asked.
const MAX_FIX_ROUNDS: u32 = 3;
/// The same error this many times in a row.
const MAX_SAME_ERROR: u32 = 3;
/// Tool calls of one piece of work.
const MAX_STEPS: u32 = 150;
/// Bytes of an error that tell it from another.
const ERROR_MARK_BYTES: usize = 200;
/// Proofs kept of one job.
const MAX_PROOFS: usize = 20;
/// The end of what a check printed, as a proof shows it.
const PROOF_LINES: usize = 3;
const PROOF_BYTES: usize = 400;
/// What a report may name as a picture or a recording of the result.
const SHOWN: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "mp4", "webm"];
/// Pictures taken from one report.
const MAX_FILES: usize = 6;

/// A program in the middle of work that gives no sign for this long may hang.
const SILENT_MS: i64 = 20 * 60_000;
/// The app looks every second while a program runs: a longer gap is no silence of the program.
const LOOK_GAP_MS: i64 = 60_000;

const ROUNDS: &str = "Lệnh kiểm đã trượt 3 lần: cho chạy tiếp thì bấm cho phép, không thì Dừng";
const REPEATED: &str = "Cùng một lỗi lặp 3 lần: cho chạy tiếp thì bấm cho phép, không thì Dừng";
const STEPS: &str = "Việc này đã quá nhiều bước: cho chạy tiếp thì bấm cho phép, không thì Dừng";

#[derive(Debug, Default)]
pub(super) struct Watch {
    steps: u32,
    failed: u32,
    error: String,
    repeats: u32,
    /// Shell calls under way, by tool use: whether each is the check.
    shells: Vec<(String, bool)>,
    /// The exit code of the last run of the check.
    pub(super) code: Option<i64>,
    /// Every run of the check, oldest first.
    pub(super) proofs: Vec<Proof>,
    /// A limit was reached: without full rights, everything that would be let through is asked of the
    /// user.
    pub(super) stuck: bool,
    /// When its program last gave a sign of life.
    alive: Option<i64>,
    /// When it was last looked at.
    looked: Option<i64>,
    /// Who gave the work was told that there is none.
    told: bool,
}

impl Watch {
    /// A sign of life.
    pub(super) fn alive(&mut self, now: i64) {
        self.alive = Some(now);
        self.told = false;
    }

    /// Whether it has been silent for too long; said once.
    fn silent(&mut self, now: i64) -> bool {
        // The computer slept: nobody could say anything.
        let slept = self
            .looked
            .replace(now)
            .is_some_and(|at| now - at > LOOK_GAP_MS);
        if slept {
            self.alive = Some(now);
        }
        let since = *self.alive.get_or_insert(now);
        let new = !self.told && now - since >= SILENT_MS;
        self.told |= new;
        new
    }

    /// A tool is about to run. Answers the words to show when a limit is reached just now.
    pub(super) fn call(&mut self, block: &Value, check: &str) -> Option<&'static str> {
        if block["name"] == "Bash"
            && let (Some(id), Some(command)) =
                (block["id"].as_str(), block["input"]["command"].as_str())
        {
            // One sent to the background answers before it has run: no proof.
            let waited = block["input"]["run_in_background"] != true;
            let proves = waited && is_check(command, check);
            self.shells.push((id.to_owned(), proves));
        }
        self.steps += 1;
        self.reach(self.steps >= MAX_STEPS, STEPS)
    }

    /// Its result is back.
    pub(super) fn result(
        &mut self,
        block: &Value,
        text: &str,
        check: &str,
        now: i64,
    ) -> Option<&'static str> {
        let id = block["tool_use_id"].as_str()?;
        let at = self.shells.iter().position(|(one, _)| one == id);
        let shell = at.map(|at| self.shells.remove(at).1);
        let failed = block["is_error"] == true;
        if shell == Some(true) {
            let code = if failed { failure(text) } else { 0 };
            self.code = Some(code);
            self.proofs.push(ran(check, code, text, now));
        }
        if !failed {
            return None;
        }
        let mark: String = text.chars().take(ERROR_MARK_BYTES).collect();
        self.repeats = if mark == self.error {
            self.repeats + 1
        } else {
            1
        };
        self.error = mark;
        self.failed += u32::from(shell == Some(true));
        let repeated = self.repeats >= MAX_SAME_ERROR;
        self.reach(self.failed >= MAX_FIX_ROUNDS, ROUNDS)
            .or_else(|| self.reach(repeated, REPEATED))
    }

    fn reach(&mut self, reached: bool, words: &'static str) -> Option<&'static str> {
        if !reached || self.stuck {
            return None;
        }
        self.stuck = true;
        Some(words)
    }

    /// The user let it go on: the counts start anew.
    pub(super) fn go_on(&mut self) {
        let (code, proofs) = (self.code, std::mem::take(&mut self.proofs));
        *self = Self {
            code,
            proofs,
            ..Self::default()
        };
    }
}

/// Tells who gave the work, once, of each worker that is in the middle of it and shows no life.
/// `true` when any was told.
pub fn tell_silent(all: &mut [Conductor], now: i64) -> bool {
    let mut silent = Vec::new();
    for one in all.iter_mut() {
        if one.lives_unseen() {
            one.watch.alive(now);
        } else if one.watch.silent(now)
            && let Some(work) = &one.doing
        {
            silent.push((one.name.clone(), work.from.clone(), work.job.clone()));
        }
    }
    let mut any = false;
    for (name, from, id) in silent {
        let Some(giver) = all.iter_mut().find(|c| c.id == from) else {
            continue;
        };
        let job = giver.jobs.iter().find(|job| job.wire.id == id);
        let Some(title) = job.map(|job| job.wire.title.clone()) else {
            continue;
        };
        let minutes = SILENT_MS / 60_000;
        let words = format!(
            "Thợ \"{name}\" đang làm phần \"{title}\" (mã {id}) nhưng đã {minutes} phút không có dấu \
             hiệu gì: không có chữ mới, không có lệnh nào đang chạy. Xem phần này, nếu nó treo \
             thì dừng rồi giao lại. App chỉ nhắc một lần."
        );
        giver.news.add(words, now);
        giver.changed();
        any = true;
    }
    any
}

impl Conductor {
    /// Nothing is expected of its program now, or what it waits for is known.
    fn lives_unseen(&self) -> bool {
        let runs = |p: &super::Process| p.asks_there || !p.commands.is_empty();
        self.doing.is_none()
            || !self.is_worker()
            || !self.mid_turn()
            || !self.asks.is_empty()
            || self.traced.runs_shell()
            || self.process.as_ref().is_some_and(runs)
    }
}

/// Adds to the proofs of a job; the oldest go when there are too many.
pub(super) fn keep(kept: &mut Vec<Proof>, new: impl Iterator<Item = Proof>) {
    kept.extend(new);
    kept.drain(..kept.len().saturating_sub(MAX_PROOFS));
}

/// The proof the result of a check gives: `block` is its `tool_result`.
#[must_use]
pub fn proof_of(check: &str, block: &Value, at: i64) -> Proof {
    let text = result_text(&block["content"]);
    let failed = block["is_error"] == true;
    ran(check, if failed { failure(&text) } else { 0 }, &text, at)
}

/// One run of a check, with the end of what it printed.
fn ran(check: &str, code: i64, text: &str, at: i64) -> Proof {
    let shown = redact(text);
    let lines: Vec<&str> = shown.lines().filter(|l| !l.trim().is_empty()).collect();
    let end = lines[lines.len().saturating_sub(PROOF_LINES)..].join("\n");
    Proof {
        at,
        ok: code == 0,
        command: Some(redact(check)),
        exit: Some(code),
        text: Some(clip(&end, PROOF_BYTES)).filter(|end| !end.is_empty()),
        file: None,
    }
}

/// The pictures a report names that are there, in `folder` or below it.
pub(super) fn pictures(report: &str, folder: &Path, at: i64) -> Vec<Proof> {
    let Ok(folder) = folder.canonicalize() else {
        return Vec::new();
    };
    let quotes = |c: char| c.is_whitespace() || "`'\"()[]<>,;".contains(c);
    let named = report.split(quotes).filter(|word| {
        let kind = Path::new(word.trim_end_matches('.')).extension();
        let kind = kind.and_then(|kind| kind.to_str());
        kind.is_some_and(|kind| SHOWN.iter().any(|one| kind.eq_ignore_ascii_case(one)))
    });
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for word in named {
        let there = folder.join(word.trim_end_matches('.')).canonicalize();
        let ours = there.ok().filter(|file| file.starts_with(&folder));
        if let Some(file) = ours.filter(|file| file.is_file() && !files.contains(file)) {
            files.push(file);
        }
    }
    files.truncate(MAX_FILES);
    let proof = |file: std::path::PathBuf| Proof {
        at,
        ok: true,
        file: Some(plain(&file)),
        ..Proof::default()
    };
    files.into_iter().map(proof).collect()
}

/// A path without the mark Windows puts before a resolved one.
fn plain(file: &Path) -> String {
    let file = file.to_string_lossy();
    file.strip_prefix(r"\\?\").unwrap_or(&file).to_owned()
}

/// Only the check itself, perhaps after a `cd`: anything after it would give another exit code.
#[must_use]
pub fn is_check(command: &str, check: &str) -> bool {
    if check.is_empty() {
        return false;
    }
    let command = command.trim();
    let after_cd = command.strip_suffix(check).and_then(|before| {
        let before = before.trim_end().strip_suffix("&&")?;
        let dir = before.trim().strip_prefix("cd ")?;
        Some(!dir.contains([';', '|', '&']))
    });
    command == check || after_cd == Some(true)
}

fn failure(text: &str) -> i64 {
    exit_code(text).unwrap_or(1)
}

/// Claude Code starts the text of a failed command with its code.
pub(super) fn exit_code(text: &str) -> Option<i64> {
    let said = text.trim_start().strip_prefix("Exit code ")?;
    said.split_whitespace().next()?.parse().ok()
}
