//! What a session learned outlives it: it writes notes, the app checks and saves them, and only
//! then is a new session opened. Compacting keeps the session.

use serde_json::json;

use super::{Conductor, Effect};
use crate::redact::{HIDDEN, redact};
use crate::wire::{ChatBody, Engine};

/// Tokens of context at which a session at rest is replaced on its own.
const CLEAR_AT: u64 = 140_000;
/// Where a session is compacted that cannot be replaced yet. Higher: compacting leaves some 125k
/// (measured on 2026-12-29), so at [`CLEAR_AT`] it would come again after a few turns.
const COMPACT_AT: u64 = 180_000;
/// What the notes must hold, so that nothing that matters is left to chance.
const SECTIONS: [&str; 6] = [
    "Mục tiêu",
    "Ràng buộc",
    "Đã quyết",
    "Đã thử hỏng",
    "Việc dở",
    "Câu hỏi mở",
];
const FENCE: &str = "```notes";
/// The most of a notebook that is kept.
const MAX_NOTE_BYTES: usize = 8 * 1024;
/// A session this big is not carried into other work, nor back after the cache has gone cold.
const BIG: u64 = 100_000;
/// How long the model's cache of a session lasts.
const COLD_MS: i64 = 3_600_000;
/// Old sessions that can still be looked up.
const MAX_OLD: usize = 20;
const KEEP: &str = "Giữ lại: các quyết định và lý do, ràng buộc người dùng nói (nguyên văn), tên \
    file, lệnh đúng, việc còn dở và câu hỏi mở.";
const NOT_NOW: &str = "Đang làm việc: đợi xong rồi dọn";
const NOTHING: &str = "Chưa có phiên để dọn";
const NOT_SAVED: &str = "Không ghi được sổ: giữ phiên cũ";
const SAVED: &str = "(App) Đã ghi sổ: lần sau mở phiên mới.";

/// The notes in a reply, filtered; else what is wrong with them.
fn notes_of(reply: &str) -> Result<String, String> {
    let after = reply.split_once(FENCE).map(|(_, rest)| rest);
    // The last fence closes it: the notes may quote code.
    let body = after.and_then(|rest| rest.rsplit_once("\n```").map(|(body, _)| body.trim()));
    let body = body.ok_or_else(|| "không có khối notes".to_owned())?;
    let missing = SECTIONS
        .iter()
        .find(|section| !body.contains(&format!("## {section}")));
    if let Some(section) = missing {
        return Err(format!("thiếu mục {section}"));
    }
    Ok(kept(body))
}

/// The notes block in what a session on another machine said, when it is whole.
#[must_use]
pub fn notes_in(said: &str) -> Option<String> {
    notes_of(said).ok()
}

/// How a session on another machine is asked for its notes, with its last answer.
#[must_use]
pub fn ask_notes_at_end() -> String {
    format!(
        "Trong câu trả lời cuối, kèm đúng một khối {FENCE} … ``` là sổ nhớ của bạn, đủ các \
         mục sau, mỗi điều kèm ngày và nguồn; không ghi khoá, mật khẩu hay nội dung .env. \
         {PROPOSE}\n{}",
        headings()
    )
}

/// What may stand in a notebook: no key, password or `.env` value, and not too much.
pub(crate) fn kept(text: &str) -> String {
    crate::job::clip(&filtered(text), MAX_NOTE_BYTES)
}

/// The same filter, nothing cut off.
pub(crate) fn filtered(text: &str) -> String {
    let lines: Vec<String> = redact(text).lines().map(hide_setting).collect();
    lines.join("\n")
}

/// A line of an `.env` file keeps only its name.
fn hide_setting(line: &str) -> String {
    let name = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    let Some((before, _)) = line.split_once('=') else {
        return line.to_owned();
    };
    let start = before.trim_end_matches(name);
    let key = &before[start.len()..];
    // As a tool shows a file: behind the number of the line, or the name of the file.
    let numbered = |mark: char| {
        let place = start.strip_suffix(mark);
        place.is_some_and(|place| place.ends_with(|c: char| c.is_ascii_digit()))
    };
    let starts = start.trim_start().is_empty()
        || start.trim_start() == "export "
        || start.ends_with(['\t', '→', ':'])
        || numbered('-');
    if key.len() > 2 && starts {
        format!("{start}{key}={HIDDEN}")
    } else {
        line.to_owned()
    }
}

/// How a request for notes starts.
const ASK: &str = "Ghi sổ trước khi app mở phiên mới";

pub(super) fn asks_notes(line: &str) -> bool {
    line.contains(ASK)
}

/// The wait for notes.
#[derive(Debug, Default)]
pub(super) struct Noting {
    pub(super) asked: bool,
    /// The turn under way compacts: the size it reads is the one from before.
    pub(super) compacts: bool,
    reply: String,
}

impl Conductor {
    /// Compacts the session (`keep`), or asks for its notes so that a new one can be opened.
    ///
    /// # Errors
    /// It works, or there is no session to tidy.
    pub fn tidy_session(&mut self, keep: bool, now: i64) -> Result<Vec<Effect>, &'static str> {
        if self.is_active() || !self.queued.is_empty() || self.noting.asked {
            return Err(NOT_NOW);
        }
        if self.session.is_none() || self.engine() != Engine::Claude {
            return Err(NOTHING);
        }
        let words = if keep {
            format!("/compact {KEEP}")
        } else {
            ask()
        };
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        let effects = self.deliver(line.to_string());
        // After its own request: from here on, what is said waits for the next session.
        self.noting = Noting {
            asked: !keep,
            compacts: keep,
            reply: String::new(),
        };
        self.changed();
        let _ = now;
        Ok(effects)
    }

    /// Asks a full session for its notes, once its report has been taken.
    pub fn tidy_if_full(&mut self, now: i64) -> Vec<Effect> {
        let full = self.context.is_some_and(|tokens| tokens >= CLEAR_AT);
        // Work from above first hands over its report: the notes would take its place.
        let owes = self.works();
        if !full || owes || !self.inbox_empty() || !self.queued.is_empty() {
            return Vec::new();
        }
        self.tidy_session(false, now).unwrap_or_default()
    }

    /// Asks a big session at rest for its notes, so that what comes next starts small.
    pub(super) fn tidy_if_big(&mut self, now: i64) -> Vec<Effect> {
        if self.context.is_none_or(|tokens| tokens < BIG) {
            return Vec::new();
        }
        self.tidy_session(false, now).unwrap_or_default()
    }

    /// Whether it rested so long that reading its whole session again costs more than its notes.
    pub(super) fn cold(&self, now: i64) -> bool {
        self.rested_at.is_some_and(|at| now - at >= COLD_MS)
    }

    /// Makes a full session smaller between two answers of work that goes on.
    fn compact_mid_work(&mut self) -> Vec<Effect> {
        let words = format!("/compact {KEEP}");
        let line = json!({ "type": "user", "message": { "role": "user", "content": words } });
        self.context = None;
        let effects = self.deliver(line.to_string());
        self.noting.compacts = true;
        effects
    }

    /// Whether closing the program would cut off a subagent or a command of its own.
    fn has_own_running(&self) -> bool {
        let own = |job: &crate::job::Entry| {
            job.wire.machine.is_none() && job.wire.to.is_none() && job.wire.state.is_active()
        };
        let commands = |process: &super::Process| !process.commands.is_empty();
        self.jobs.iter().any(own) || self.process.as_ref().is_some_and(commands)
    }

    /// A full session whose work goes on: replaced through its notes when only others work, else
    /// compacted.
    fn shrink_mid_work(&mut self) -> Vec<Effect> {
        if self.has_own_running() {
            let full = self.context.is_some_and(|tokens| tokens >= COMPACT_AT);
            return if full {
                self.compact_mid_work()
            } else {
                Vec::new()
            };
        }
        // What waits is told first; the end of that turn looks again.
        if !self.queued.is_empty() || !self.asks.is_empty() {
            return Vec::new();
        }
        let line = json!({ "type": "user", "message": { "role": "user", "content": ask() } });
        let effects = self.deliver(line.to_string());
        self.noting = Noting {
            asked: true,
            ..Noting::default()
        };
        effects
    }

    /// What a new program is given. A request for notes goes alone: read together with new work, its
    /// answer would pass for the report on that work.
    pub(super) fn lines_to_start(&mut self) -> Vec<String> {
        let mut lines = std::mem::take(&mut self.queued);
        if !self.noting.asked {
            return lines;
        }
        if lines.first().is_some_and(|line| asks_notes(line)) {
            self.queued = lines.split_off(1);
        } else {
            // The program that was asked is gone: its session goes on.
            self.noting = Noting::default();
        }
        lines
    }

    /// The session is lost, and with it what notes would tell.
    pub(super) fn forget_notes(&mut self) {
        self.queued.retain(|line| !asks_notes(line));
        self.noting = Noting::default();
    }

    /// Keeps the words of the reply while notes are waited for.
    pub(super) fn hear_notes(&mut self, text: &str) {
        if self.noting.asked {
            self.noting.reply.push_str(text);
            self.noting.reply.push('\n');
        }
    }

    /// At the end of a turn: hands over the notes asked for, or asks a full session at rest.
    pub(super) fn after_turn(&mut self, ok: bool, now: i64) -> Vec<Effect> {
        if std::mem::take(&mut self.noting.compacts) {
            return Vec::new();
        }
        if !self.noting.asked {
            let full = self.context.is_some_and(|tokens| tokens >= CLEAR_AT);
            let waits = !self.queued.is_empty() || self.jobs.iter().any(|j| !j.over());
            if ok && full && waits && self.engine() == Engine::Claude {
                return self.shrink_mid_work();
            }
            if ok && full {
                return self.tidy_if_full(now);
            }
            return Vec::new();
        }
        let reply = std::mem::take(&mut self.noting.reply);
        match notes_of(&reply) {
            Ok(text) if ok => vec![Effect::Notes { text }],
            Ok(_) => self.keep_session("lượt ghi sổ bị lỗi", now),
            Err(why) => self.keep_session(&why, now),
        }
    }

    fn keep_session(&mut self, why: &str, now: i64) -> Vec<Effect> {
        self.noting = Noting::default();
        let text = format!("{NOT_SAVED} ({why})");
        self.say(ChatBody::Error { text }, now);
        Vec::new()
    }

    /// The notes were written, or not. Only written ones let the session go.
    pub fn notes_saved(&mut self, saved: bool, now: i64) -> Vec<Effect> {
        if !saved {
            let mut effects = self.keep_session("không ghi được tệp", now);
            effects.extend(self.send_held());
            return effects;
        }
        self.noting = Noting::default();
        if let Some(session) = self.session.take() {
            self.old.push(session);
            let excess = self.old.len().saturating_sub(MAX_OLD);
            self.old.drain(..excess);
        }
        self.context = None;
        let text = SAVED.to_owned();
        self.say(ChatBody::Text { text }, now);
        self.close(now)
    }
}

const PROPOSE: &str = "Điều cả dự án nên biết (nếu có) ghi thêm mục `## Điểm chung`, mỗi điều \
    một dòng gạch đầu dòng.";

fn headings() -> String {
    let headings: Vec<String> = SECTIONS.iter().map(|one| format!("## {one}")).collect();
    headings.join("\n")
}

fn ask() -> String {
    format!(
        "{ASK} cho bạn. Trả lời đúng một khối {FENCE} … ``` với đủ \
         các mục sau, giữ nguyên văn số liệu, tên, lệnh; mỗi điều kèm ngày và nguồn (commit hay \
         việc); không ghi khoá, mật khẩu hay nội dung .env; không làm gì khác. {PROPOSE}\n{}",
        headings()
    )
}

#[cfg(test)]
mod mid_work {
    use serde_json::{Value, json};

    use crate::conductor::{Conductor, Effect};
    use crate::wire::JobState;

    fn feed(c: &mut Conductor, generation: u64, event: &Value) -> Vec<Effect> {
        c.line(generation, event.to_string().as_bytes(), 2)
    }

    fn say(text: &str, tokens: u64) -> Value {
        json!({ "type": "assistant", "parent_tool_use_id": null, "message": {
            "usage": { "input_tokens": 10, "cache_read_input_tokens": tokens },
            "content": [{ "type": "text", "text": text }] } })
    }

    /// A project in its first turn, one part of its plan running with a worker or by itself.
    fn project(worker: Option<&str>) -> (Conductor, u64) {
        let mut c = Conductor::new("o1", "Dự án", "/tmp/x", 0);
        let effects = c.send("Làm", None, 1).unwrap();
        let generation = effects.iter().find_map(|effect| match effect {
            Effect::Spawn { generation, .. } => Some(*generation),
            _ => None,
        });
        let g = generation.unwrap();
        let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" });
        feed(&mut c, g, &init);
        let plan = "```plan\n[{\"id\":\"1\",\"title\":\"Sửa\"}]\n```";
        feed(&mut c, g, &say(plan, 1_000));
        let job = &mut c.jobs.first_mut().expect("the plan made a job").wire;
        job.to = worker.map(str::to_owned);
        job.state = JobState::Run;
        (c, g)
    }

    /// The end of a turn that read `tokens`: what is written to the program.
    fn ends(c: &mut Conductor, g: u64, tokens: u64) -> String {
        feed(c, g, &say("đang chờ thợ", tokens));
        let done = json!({ "type": "result", "is_error": false, "result": "ok" });
        let effects = feed(c, g, &done);
        let lines = effects.iter().filter_map(|effect| match effect {
            Effect::Write { line, .. } => Some(line.as_str()),
            _ => None,
        });
        lines.collect()
    }

    /// TC-CLEAR-01: a project whose workers go on hands over by its notes: compacting leaves it
    /// nearly as full as it was.
    #[test]
    fn a_full_project_that_waits_for_workers_writes_notes_for_a_new_session() {
        let (mut c, g) = project(Some("w1"));
        let written = ends(&mut c, g, 150_000);
        assert!(written.contains("Ghi sổ"), "{written}");
        assert!(!written.contains("/compact"), "{written}");
        let effects = c.notes_saved(true, 3);
        assert!(
            matches!(effects[..], [Effect::CloseStdin { .. }]),
            "{effects:?}"
        );
        assert!(c.jobs.iter().any(|job| !job.over()), "the part goes on");
    }

    /// TC-CLEAR-02: its own subagents would end with the program, so there it is compacted, and
    /// only once: the size read while compacting is the old one.
    #[test]
    fn a_session_with_its_own_subagents_is_compacted_once() {
        let (mut c, g) = project(None);
        assert_eq!(ends(&mut c, g, 150_000), "", "room is left");
        assert!(ends(&mut c, g, 190_000).contains("/compact"));
        assert_eq!(ends(&mut c, g, 190_000), "", "the turn that compacts");
        assert!(ends(&mut c, g, 190_000).contains("/compact"), "full anew");
    }
}
