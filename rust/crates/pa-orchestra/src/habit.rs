//! How the project wants something done, from now on: a correction of the user's that the conductor
//! wrote down. The user reads it first; then it is a file of the project, as Claude Code reads it:
//! a rule for every session, or a skill for when it fits.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::wire::Habit;

const OPEN: &str = "```habit";
const CLOSE: &str = "```";
/// The name becomes the name of a file or folder.
const MAX_NAME: usize = 40;
const MAX_WHEN: usize = 200;
/// A habit is short: it costs tokens in every session that reads it.
const MAX_TEXT: usize = 4_000;

/// Splits `text` into what the user reads and the habit it proposes; a block that is none is hidden
/// all the same.
pub(crate) fn take(text: &str) -> (String, Option<Habit>) {
    let Some((before, rest)) = text.split_once(OPEN) else {
        return (text.to_owned(), None);
    };
    let (block, after) = rest.split_once(CLOSE).unwrap_or((rest, ""));
    let shown = [before.trim(), after.trim()].join("\n\n");
    (shown.trim().to_owned(), read(block))
}

fn read(block: &str) -> Option<Habit> {
    let said: Value = serde_json::from_str(block).ok()?;
    let word = |key: &str, max: usize| -> String {
        let said = said[key].as_str().unwrap_or_default().trim();
        said.chars().take(max).collect()
    };
    let habit = Habit {
        name: said["name"].as_str()?.to_owned(),
        when: word("when", MAX_WHEN),
        always: said["always"] == true,
        text: word("text", MAX_TEXT),
    };
    (is_plain(&habit.name) && !habit.text.is_empty()).then_some(habit)
}

/// Nothing but small letters, digits and single dashes inside: never a path.
fn is_plain(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let edges = name.starts_with('-') || name.ends_with('-');
    !name.is_empty() && name.len() <= MAX_NAME && !edges && name.chars().all(plain)
}

/// What the program is told when the user corrects how it works.
pub(crate) fn ask(words: &str) -> String {
    format!(
        "(App) Người dùng sửa cách làm việc: {words}\n\
         Viết lại thành một nếp để mọi phiên sau theo, ngắn, chỉ điều người dùng nói. Trả lời đúng \
         một khối, không làm gì khác, không tự ghi file:\n\
         {OPEN}\n{{\"name\":\"ten-khong-dau\",\"when\":\"khi nào dùng, một câu\",\"always\":true,\
         \"text\":\"phải làm gì, vì sao\"}}\n{CLOSE}\n\
         \"always\" true: luật đúng cho mọi việc của dự án; false: các bước chỉ dùng khi gặp loại việc \
         ở \"when\". Đã có nếp nói về điều này trong .claude/rules hay .claude/skills thì dùng lại \
         đúng tên nó và viết cả bản mới."
    )
}

impl Habit {
    /// Where it is kept, below the project's folder.
    #[must_use]
    pub fn file(&self, project: &Path) -> PathBuf {
        let folder = project.join(".claude");
        if self.always {
            return folder.join("rules").join(format!("{}.md", self.name));
        }
        folder.join("skills").join(&self.name).join("SKILL.md")
    }

    /// Writes it into the project; `replace` lets it take the place of an older one.
    ///
    /// # Errors
    /// One of this name is there, or the file cannot be written.
    pub fn write(&self, project: &Path, replace: bool) -> io::Result<PathBuf> {
        if !is_plain(&self.name) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let file = self.file(project);
        if file.exists() && !replace {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let text = crate::conductor::filtered_notes(self.text.trim());
        let whole = if self.always {
            format!("{text}\n")
        } else {
            // A JSON string is a YAML string too: no word of it can end the head.
            let when = Value::from(crate::redact::redact(&self.when));
            format!(
                "---\nname: {}\ndescription: {when}\n---\n\n{text}\n",
                self.name
            )
        };
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&file, whole)?;
        Ok(file)
    }
}
