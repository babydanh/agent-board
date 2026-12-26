//! What the app sees for itself while work from above runs: the check and its exit code, and the
//! points where it stops letting things through and asks the user.

use serde_json::Value;

/// Failed runs of the check before the user is asked.
const MAX_FIX_ROUNDS: u32 = 3;
/// The same error this many times in a row.
const MAX_SAME_ERROR: u32 = 3;
/// Tool calls of one piece of work.
const MAX_STEPS: u32 = 150;
/// Bytes of an error that tell it from another.
const ERROR_MARK_BYTES: usize = 200;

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
    /// A limit was reached: everything that would be let through is asked of the user.
    pub(super) stuck: bool,
}

impl Watch {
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
    pub(super) fn result(&mut self, block: &Value, text: &str) -> Option<&'static str> {
        let id = block["tool_use_id"].as_str()?;
        let at = self.shells.iter().position(|(one, _)| one == id);
        let shell = at.map(|at| self.shells.remove(at).1);
        let failed = block["is_error"] == true;
        if shell == Some(true) {
            self.code = Some(if failed { exit_code(text) } else { 0 });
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
        let code = self.code;
        *self = Self {
            code,
            ..Self::default()
        };
    }
}

/// Only the check itself, perhaps after a `cd`: anything after it would give another exit code.
fn is_check(command: &str, check: &str) -> bool {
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

/// Claude Code starts the text of a failed command with its code.
fn exit_code(text: &str) -> i64 {
    let said = text.trim_start().strip_prefix("Exit code ");
    let code = said.and_then(|rest| rest.split_whitespace().next());
    code.and_then(|code| code.parse().ok()).unwrap_or(1)
}
