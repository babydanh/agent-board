//! The head's Claude Code in a terminal of the app, where the user sees and types in it as in any
//! other. Nothing of its screen is read: what it says comes from the session file Claude Code
//! writes, and whether it works from the note it keeps for its process. Both are told on as the
//! lines of a hidden program, so the conductor needs to know little of the difference.

use std::collections::VecDeque;
use std::fmt::Debug;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{MissedTickBehavior, interval, sleep};

use crate::copies;
use crate::process::Event;

/// How often its files are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(400);
/// Looks until it is shown although it has not said it is ready: it may ask whether to trust the folder.
const SHOW_AFTER: u32 = 15;
/// Looks at rest until a turn is over: its last words may be written after it rests.
const CALM: u32 = 2;
/// The same after the app typed something that may not have started a turn yet.
const CALM_AFTER_TYPING: u32 = 20;
/// Looks until the key that closes a question is pressed again: the first may only leave its text field.
const CLOSE_AGAIN: u32 = 5;
/// Between a pasted text and its Enter, or the Enter counts as part of the text.
const BEFORE_ENTER: Duration = Duration::from_millis(300);
/// How long it may take to leave.
const LEAVES_WITHIN: Duration = Duration::from_secs(5);
const INSTEAD: &str = "instead";
/// Most read of the session file at one look.
const MAX_READ: u64 = 8 * 1024 * 1024;

/// What to run in a terminal.
#[derive(Debug)]
pub struct Start {
    /// The program.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Where it runs.
    pub folder: String,
    /// Variables on top of the app's; an empty one counts as not set.
    pub env: Vec<(String, String)>,
}

/// A terminal that was opened, or why not.
pub type Opening<'a> = Pin<Box<dyn Future<Output = Result<Arc<dyn Screen>, String>> + Send + 'a>>;

/// Opens the terminals of the app.
pub trait Screens: Debug + Send + Sync {
    /// Runs the program in a terminal of this conductor.
    fn open<'a>(&'a self, conductor: &'a str, start: Start) -> Opening<'a>;
}

/// One terminal.
pub trait Screen: Send + Sync {
    /// The process in it; 0 while it is not known.
    fn pid(&self) -> u32;
    /// Types into it.
    fn write(&self, text: &str);
    /// The user has typed something and not sent it.
    fn is_typing(&self) -> bool;
    /// Its program is gone.
    fn has_ended(&self) -> bool;
    /// What its program ended with; 0 while it runs, or when it left as it should.
    fn code(&self) -> i64 {
        0
    }
    /// Why its terminal failed, in the words of what failed it; empty when nothing did.
    fn error(&self) -> String {
        String::new()
    }
    /// Ends its program.
    fn close(&self);
}

/// Reads what Claude Code writes down of one process.
#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub(crate) struct Follower {
    home: PathBuf,
    folder: String,
    /// The conversation goes on: what the file holds already was told before.
    resumed: bool,
    session: Option<String>,
    at: u64,
    /// The start of a line whose end is not written yet.
    rest: Vec<u8>,
    busy: bool,
    /// What its note said last.
    idle: bool,
    asks: bool,
    calm: u32,
    enough: u32,
    /// Texts of the app that have not shown up in the file.
    own: u32,
}

impl Follower {
    pub(crate) fn new(home: PathBuf, folder: String, resumed: bool) -> Self {
        Self {
            home,
            folder,
            resumed,
            session: None,
            at: 0,
            rest: Vec::new(),
            busy: false,
            idle: false,
            asks: false,
            calm: 0,
            enough: CALM,
            own: 0,
        }
    }

    fn is_ready(&self) -> bool {
        self.session.is_some() && !self.busy
    }

    /// The app typed a text: a turn comes.
    fn typed(&mut self) {
        self.own += 1;
        self.busy = true;
        self.calm = 0;
        self.enough = CALM_AFTER_TYPING;
    }

    /// What is new, as lines of a hidden program. Reads two small pieces of files.
    fn look(&mut self, pid: u32) -> Vec<Value> {
        let mut events = Vec::new();
        let note = self.home.join("sessions").join(format!("{pid}.json"));
        let note = std::fs::read(note).ok();
        let note: Option<Value> = note.and_then(|text| serde_json::from_slice(&text).ok());
        let Some(note) = note else {
            return events;
        };
        if let Some(session) = note["sessionId"].as_str()
            && self.session.as_deref() != Some(session)
        {
            self.follow(session);
            events.push(json!({ "type": "screen", "subtype": "session", "session_id": session }));
        }
        let works = note["status"] != "idle";
        self.idle = !works;
        let said = self.read();
        if (works || !said.is_empty()) && !self.busy {
            self.busy = true;
            events.push(json!({ "type": "system", "subtype": "init", "session_id": self.session }));
        }
        if works || !said.is_empty() {
            self.calm = 0;
            self.enough = CALM;
        } else if self.busy {
            self.calm += 1;
        }
        events.extend(said);
        let asks = note["status"] == "waiting";
        if asks != self.asks {
            self.asks = asks;
            let subtype = if asks { "asks" } else { "answered" };
            events.push(json!({ "type": "screen", "subtype": subtype }));
        }
        if self.busy && self.calm >= self.enough {
            self.busy = false;
            self.own = 0;
            events.push(
                json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" }),
            );
        }
        events
    }

    /// Another conversation: from its start when it is new, else from here on.
    fn follow(&mut self, session: &str) {
        let first = self.session.is_none();
        self.session = Some(session.to_owned());
        self.rest.clear();
        let known = std::fs::metadata(self.file()).map_or(0, |file| file.len());
        self.at = if first && !self.resumed { 0 } else { known };
    }

    fn file(&self) -> PathBuf {
        let session = self.session.as_deref().unwrap_or_default();
        copies::transcript(&self.home, &self.folder, session)
    }

    fn read(&mut self) -> Vec<Value> {
        let mut new = Vec::new();
        if let Ok(mut file) = File::open(self.file())
            && file.seek(SeekFrom::Start(self.at)).is_ok()
        {
            let _ = file.take(MAX_READ).read_to_end(&mut new);
        }
        self.at += new.len() as u64;
        self.rest.append(&mut new);
        let Some(end) = self.rest.iter().rposition(|byte| *byte == b'\n') else {
            return Vec::new();
        };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        let lines = lines.split(|byte| *byte == b'\n');
        let entries = lines.filter_map(|line| serde_json::from_slice::<Value>(line).ok());
        entries.filter_map(|entry| self.told(&entry)).collect()
    }

    /// An entry of the session file as a line of a hidden program; nothing for what neither the
    /// user nor the conductor said.
    fn told(&mut self, entry: &Value) -> Option<Value> {
        let kind = entry["type"].as_str()?;
        let aside = ["isSidechain", "isMeta", "isCompactSummary"];
        if aside.iter().any(|name| entry[name] == true) {
            return None;
        }
        let message = &entry["message"];
        let result = |block: &Value| block["type"] == "tool_result";
        let results = message["content"]
            .as_array()
            .is_some_and(|all| all.iter().any(result));
        match kind {
            "assistant" => Some(json!({ "type": kind, "parent_tool_use_id": null,
                "error": entry["error"], "message": message })),
            "user" if results => Some(
                json!({ "type": kind, "parent_tool_use_id": null, "message": message,
                    "tool_use_result": entry["toolUseResult"] }),
            ),
            "user" => {
                let text = words_of(&message["content"]);
                // Commands, their output and notices are put in as tags.
                if text.is_empty() || text.starts_with('<') || text.starts_with("[Request interr") {
                    return None;
                }
                if self.own > 0 {
                    self.own -= 1;
                    return None;
                }
                Some(json!({ "type": "screen", "subtype": "typed", "text": text }))
            }
            _ => None,
        }
    }
}

fn words_of(content: &Value) -> String {
    let text = content.as_str().map(str::to_owned);
    let text = text.unwrap_or_else(|| {
        let blocks = content.as_array().map_or(&[][..], Vec::as_slice);
        let texts: Vec<&str> = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
        texts.join("\n")
    });
    text.trim().to_owned()
}

/// The text of a message for a hidden program; its other lines mean nothing here.
fn message_in(line: &str) -> Option<String> {
    let line: Value = serde_json::from_str(line).ok()?;
    let text = words_of(&line["message"]["content"]);
    (line["type"] == "user" && !text.is_empty()).then_some(text)
}

/// An answer that takes the place of the question that stands on the screen.
fn answer_in(line: &str) -> Option<String> {
    let line: Value = serde_json::from_str(line).ok()?;
    let text = line["text"].as_str().filter(|text| !text.is_empty())?;
    (line["type"] == "screen" && line["subtype"] == INSTEAD).then(|| text.to_owned())
}

/// The line that gives the program `words` instead of an answer to its question: the question is
/// closed, and they come as the next message. No choice is pressed, so none can be the wrong one.
pub(crate) fn instead(words: &str) -> String {
    json!({ "type": "screen", "subtype": INSTEAD, "text": words }).to_string()
}

/// Pastes a text into the prompt and sends it.
async fn submit(screen: &dyn Screen, follower: &mut Follower, text: &str) {
    screen.write(&pasted(text));
    sleep(BEFORE_ENTER).await;
    screen.write("\r");
    follower.typed();
}

/// Follows one terminal until its program is gone.
pub(crate) async fn follow(
    screen: Arc<dyn Screen>,
    mut follower: Follower,
    mut lines: mpsc::Receiver<String>,
    mut killed: oneshot::Receiver<()>,
    on_event: impl Fn(Event<'_>) + Send + Sync,
) {
    let tell = |event: &Value| on_event(Event::Line(event.to_string().as_bytes()));
    let mut waiting = VecDeque::new();
    let mut answer: Option<(String, u32)> = None;
    let mut clock = interval(LOOK_EVERY);
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let (mut open, mut looks, mut shown) = (true, 0, false);
    loop {
        tokio::select! {
            biased;
            _ = &mut killed => return leave(&*screen).await,
            line = lines.recv(), if open => {
                if let Some(line) = line {
                    answer = answer_in(&line).map(|text| (text, 0)).or(answer);
                    waiting.extend(message_in(&line));
                } else {
                    open = false;
                    screen.close();
                }
                continue;
            }
            _ = clock.tick() => {}
        }
        // Before the look, which then also reads its last words.
        let ended = screen.has_ended();
        let pid = screen.pid();
        let looked = tokio::task::spawn_blocking(move || {
            let events = follower.look(pid);
            (follower, events)
        });
        let Ok((back, events)) = looked.await else {
            return leave(&*screen).await;
        };
        follower = back;
        events.iter().for_each(tell);
        if ended {
            return on_event(Event::Exited(&why_ended(screen.code(), &screen.error())));
        }
        looks += 1;
        if !shown && (follower.is_ready() || looks > SHOW_AFTER) {
            shown = true;
            tell(&json!({ "type": "screen", "subtype": "ready" }));
        }
        if let Some((text, tries)) = &mut answer {
            if follower.idle {
                submit(&*screen, &mut follower, text).await;
                answer = None;
            } else if follower.asks {
                if *tries % CLOSE_AGAIN == 0 {
                    screen.write("\u{1b}");
                }
                *tries += 1;
            }
        } else if screen.is_typing() {
            tell(&json!({ "type": "screen", "subtype": "typing" }));
        } else if follower.is_ready()
            && let Some(text) = waiting.pop_front()
        {
            submit(&*screen, &mut follower, &text).await;
            tell(&json!({ "type": "screen", "subtype": "written" }));
        }
    }
}

/// The user sees no more of it than this: its terminal is gone.
fn why_ended(code: i64, error: &str) -> String {
    match (code, error) {
        (0, "") => String::new(),
        (_, "") => format!("cmd tắt với mã {code}"),
        _ => format!("cmd tắt với mã {code}: {error}"),
    }
}

/// The text as one paste. A control character in it could end the paste, and the rest would be keys.
fn pasted(text: &str) -> String {
    let kept = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    let text: String = text.chars().filter(kept).collect();
    format!("\u{1b}[200~{text}\u{1b}[201~")
}

/// Ends the program and waits for its end: the next one opens the same conversation.
async fn leave(screen: &dyn Screen) {
    screen.close();
    let gone = async {
        while !screen.has_ended() {
            sleep(Duration::from_millis(50)).await;
        }
    };
    let _ = tokio::time::timeout(LEAVES_WITHIN, gone).await;
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;

#[cfg(test)]
mod why_tests {
    use super::why_ended;

    /// TC-SCREEN-34: the line the user reads says what failed, not only that something did.
    #[test]
    fn the_reason_of_the_terminal_is_said_with_its_code() {
        assert_eq!(why_ended(0, ""), "");
        assert_eq!(why_ended(3, ""), "cmd tắt với mã 3");
        let long = "spawn failed (os error 206)";
        assert_eq!(why_ended(1, long), format!("cmd tắt với mã 1: {long}"));
    }
}
