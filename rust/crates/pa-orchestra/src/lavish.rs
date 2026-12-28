//! The block a program names a page in that it made to be looked at: a fenced `lavish` block with
//! `{"file","title","question"}`. The page itself is a file in `.lavish/` of its folder.

use serde::{Deserialize, Serialize};

use crate::job::clip;

/// The folder in a project its pages are in; nothing else of the project is ever shown.
pub const FOLDER: &str = ".lavish";
const OPEN: &str = "```lavish";
const CLOSE: &str = "```";
const MAX_NAME: usize = 100;
const MAX_TITLE_BYTES: usize = 200;
const MAX_QUESTION_BYTES: usize = 2048;

/// A page that was named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// Its file in [`FOLDER`].
    pub file: String,
    /// What it shows.
    #[serde(default)]
    pub title: String,
    /// What the user is asked about it.
    #[serde(default)]
    pub question: String,
}

/// The words without the blocks, and the pages they name. A block that names none stays as text.
#[must_use]
pub fn take(text: &str) -> (String, Vec<Named>) {
    let mut pages = Vec::new();
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        let body = &rest[at + OPEN.len()..];
        // Without an end the words were cut off inside the block.
        let Some(end) = body.find(CLOSE) else { break };
        shown.push_str(&rest[..at]);
        match named(&body[..end]) {
            Some(page) => pages.push(page),
            None => shown.push_str(&rest[at..at + OPEN.len() + end + CLOSE.len()]),
        }
        rest = &body[end + CLOSE.len()..];
    }
    shown.push_str(rest);
    (shown.trim().to_owned(), pages)
}

fn named(block: &str) -> Option<Named> {
    let mut page: Named = serde_json::from_str(block).ok()?;
    let file = page.file.replace('\\', "/");
    let file = file.trim_start_matches("./");
    let file = file.strip_prefix(".lavish/").unwrap_or(file);
    if !is_page(file) {
        return None;
    }
    let file = file.to_owned();
    page.question = clip(page.question.trim(), MAX_QUESTION_BYTES);
    let title = page.title.trim();
    let title = if title.is_empty() { &file } else { title };
    page.title = clip(title, MAX_TITLE_BYTES);
    page.file = file;
    Some(page)
}

/// Whether it is the name of a page right in the folder, and no way out of it.
fn is_page(file: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || " ._-".contains(c);
    file.len() <= MAX_NAME
        && !file.starts_with('.')
        && file.to_ascii_lowercase().ends_with(".html")
        && file.chars().all(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_page_leaves_the_words() {
        let block = "```lavish\n{\"file\":\".lavish/so-sanh.html\",\"title\":\"Hai bản\",\"question\":\"Chọn bản nào?\"}\n```";
        let (shown, pages) = take(&format!("Xong rồi.\n\n{block}\n\nMời xem."));
        assert_eq!(shown, "Xong rồi.\n\n\n\nMời xem.");
        let page = Named {
            file: "so-sanh.html".to_owned(),
            title: "Hai bản".to_owned(),
            question: "Chọn bản nào?".to_owned(),
        };
        assert_eq!(pages, [page]);
        assert_eq!(take(&format!("{block}{block}")).1.len(), 2);
    }

    #[test]
    fn a_file_outside_the_folder_is_no_page() {
        for file in [
            "../a.html",
            ".lavish/../a.html",
            "/etc/a.html",
            "C:/a.html",
            "sub/a.html",
            "a.html:x.html",
            ".hidden.html",
            "a%2fb.html",
            "a.svg",
            "",
        ] {
            let block = format!("```lavish\n{}\n```", serde_json::json!({ "file": file }));
            assert_eq!(take(&block), (block.clone(), Vec::new()), "{file}");
        }
    }

    #[test]
    fn a_block_cut_off_or_broken_stays_as_words() {
        for text in [
            "```lavish\n{\"file\":\"a.html\"}",
            "```lavish\nkhông phải\n```",
            "```js\n1\n```",
        ] {
            assert_eq!(take(text), (text.to_owned(), Vec::new()));
        }
    }
}
