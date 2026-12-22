//! The coordination tab (`coordinationText.ts`, `handoffFiles.ts`): agent
//! messages without their delivery wrapper, and the handoff notes of each
//! checkout: `HANDOFF.md` at its root and `openspec/changes/<id>/handoff.md`
//! of each open change (archived changes are finished work).

use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{iso_time, js_prefix, js_trim, js_trim_end};

/// Bytes read from each handoff file; a note is a page or two.
const HANDOFF_MAX_BYTES: u64 = 65_536;
const SECTION_MAX: usize = 300;

#[expect(clippy::unwrap_used, reason = "fixed patterns, checked by the tests")]
static NOTICE_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[Tin từ [^\]]+\] ?").unwrap());
#[expect(clippy::unwrap_used, reason = "fixed patterns, checked by the tests")]
static REPLY_GUIDANCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n?\(Trả lời nếu cần:[^\n]*\)\s*$").unwrap());
#[expect(clippy::unwrap_used, reason = "fixed patterns, checked by the tests")]
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^##\s+").unwrap());

/// A notice without the lane delivery wrapper and the trailing reply instructions.
pub(crate) fn message_content(content: &str) -> String {
    let unwrapped = NOTICE_PREFIX.replace(content, "");
    let bare = REPLY_GUIDANCE.replace(&unwrapped, "");
    js_trim_end(&bare).to_owned()
}

/// The text under `## <name>` up to the next level-two heading, trimmed and capped.
pub(crate) fn handoff_section(markdown: &str, name: &str) -> String {
    let lines: Vec<&str> = markdown
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let title = format!("## {name}");
    let Some(heading) = lines.iter().position(|line| js_trim(line) == title) else {
        return String::new();
    };
    let end = lines[heading + 1..]
        .iter()
        .position(|line| HEADING.is_match(line))
        .map_or(lines.len(), |offset| heading + 1 + offset);
    js_prefix(js_trim(&lines[heading + 1..end].join("\n")), SECTION_MAX)
}

/// One handoff note: its path relative to the checkout, its modification time (ISO) and text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HandoffFile {
    pub(crate) path: String,
    pub(crate) modified_at: String,
    pub(crate) text: String,
}

/// Every handoff file of `worktree`, root `HANDOFF.md` first. Unreadable files are skipped.
pub(crate) fn read_handoff_files(worktree: &str) -> Vec<HandoffFile> {
    let root = Path::new(worktree);
    let mut candidates = vec![("HANDOFF.md".to_owned(), root.join("HANDOFF.md"))];
    let changes = root.join("openspec").join("changes");
    if let Ok(entries) = std::fs::read_dir(&changes) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != "archive" && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                candidates.push((
                    format!("openspec/changes/{name}/handoff.md"),
                    changes.join(&name).join("handoff.md"),
                ));
            }
        }
    }
    candidates
        .into_iter()
        .filter_map(|(relative, file)| read_one(relative, &file))
        .collect()
}

fn read_one(relative: String, file: &Path) -> Option<HandoffFile> {
    let handle = std::fs::File::open(file).ok()?;
    let meta = handle.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    handle
        .take(HANDOFF_MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let modified = meta.modified().ok()?;
    let ms = chrono::DateTime::<chrono::Utc>::from(modified).timestamp_millis();
    Some(HandoffFile {
        path: relative,
        modified_at: iso_time(ms),
        text: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wrapper_should_be_removed() {
        let raw = "[Tin từ Helper] xem src/a.ts\n(Trả lời nếu cần: who.py send)";
        assert_eq!(message_content(raw), "xem src/a.ts");
    }

    #[test]
    fn a_section_should_end_at_the_next_heading() {
        let text = "## Mục tiêu\r\nPort it\n## Trạng thái\nĐang làm\n";
        assert_eq!(handoff_section(text, "Mục tiêu"), "Port it");
    }

    #[test]
    fn a_missing_section_should_be_empty() {
        assert_eq!(handoff_section("# x", "Mục tiêu"), "");
    }

    #[test]
    fn a_checkout_without_notes_should_have_none() {
        let dir = std::env::temp_dir().join("pa-ledger-no-handoff");
        assert_eq!(read_handoff_files(&dir.to_string_lossy()), Vec::new());
    }
}
