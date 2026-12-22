//! Reads of the head of an omp session file: its title and the working directory its header
//! records. Only the first 8 KiB are read.

use std::path::Path;

use serde_json::Value;

use crate::company::store::FileStore;

/// Bytes read from the head of a session file; the title sits in its first lines.
const HEAD_BYTES: usize = 8 * 1024;
const TITLE_MAX_UTF16: usize = 200;

/// JavaScript's `String.prototype.trim`: Rust's `trim` also strips U+0085 and misses U+FEFF.
pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

/// The first two lines of the head of a file; `None` when it cannot be read. Node's `split('\n', 2)`.
fn read_head(fs: &impl FileStore, file: &Path) -> Option<(String, String)> {
    let bytes = fs.read_range(file, 0, HEAD_BYTES).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.split('\n');
    let first = lines.next().unwrap_or_default().to_owned();
    let second = lines.next().unwrap_or_default().to_owned();
    Some((first, second))
}

/// `slice(0, 200)` over UTF-16 units, never leaving half a surrogate pair.
fn clip_utf16(text: &str) -> String {
    let mut units = 0;
    let mut end = 0;
    for (index, c) in text.char_indices() {
        units += c.len_utf16();
        if units > TITLE_MAX_UTF16 {
            break;
        }
        end = index + c.len_utf8();
    }
    text[..end].to_owned()
}

/// The `title` of one head line when it is a `title` or `session` entry carrying one.
fn title_of_line(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line).ok()?;
    let entry = value.as_object()?;
    let kind = entry.get("type")?.as_str()?;
    if kind != "title" && kind != "session" {
        return None;
    }
    let title = js_trim(entry.get("title")?.as_str()?);
    (!title.is_empty()).then(|| clip_utf16(title))
}

/// The human title of one session file, read from its head only: omp writes it as a `title` line
/// or in the `session` header. A file that cannot be read has none.
#[must_use]
pub fn read_omp_session_title(fs: &impl FileStore, file: &Path) -> Option<String> {
    let (first, second) = read_head(fs, file)?;
    title_of_line(&first).or_else(|| title_of_line(&second))
}

/// The working directory a session file's header records: the `cwd` of its first line, the omp
/// `session` header. `None` when the file has none or cannot be read.
#[must_use]
pub fn read_omp_session_cwd(fs: &impl FileStore, file: &Path) -> Option<String> {
    let (first, _) = read_head(fs, file)?;
    let value: Value = serde_json::from_str(&first).ok()?;
    let entry = value.as_object()?;
    if entry.get("type")?.as_str()? != "session" {
        return None;
    }
    let cwd = entry.get("cwd")?.as_str()?;
    (!cwd.is_empty()).then(|| cwd.to_owned())
}
