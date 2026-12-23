//! Long lists in pages (`core/src/orchestra.ts`): `after` is what the page before gave as `next`.

use pa_orchestra::contract::{Page, PastLine};

use super::redact::redact;

/// Longest text of one line of a past conversation.
const LINE_CHARS: usize = 4000;
/// Text of one page of a conversation; a page stays well under what a message may hold.
const PAGE_BYTES: usize = 128 * 1024;
const PAGE_LINES: usize = 100;

/// `size` items from where `after` says, newest or best first as they came.
pub(in crate::orchestra) fn page<T>(items: Vec<T>, after: Option<&str>, size: usize) -> Page<T> {
    let from = after.and_then(|after| after.parse().ok()).unwrap_or(0);
    let total = items.len();
    let items: Vec<T> = items.into_iter().skip(from).take(size).collect();
    let end = from + items.len();
    Page {
        items,
        next: (end < total).then(|| end.to_string()),
    }
}

/// A line as it may be shown: secret-looking text hidden, and not too long.
fn shown(mut line: PastLine) -> PastLine {
    let text = redact(&line.text);
    line.text = match text.char_indices().nth(LINE_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    };
    line
}

/// A page of a conversation in reading order: the newest lines first, `after` counts the newest
/// ones already given.
pub(in crate::orchestra) fn page_back(
    mut lines: Vec<PastLine>,
    after: Option<&str>,
) -> Page<PastLine> {
    let given = after.and_then(|after| after.parse().ok()).unwrap_or(0);
    let total = lines.len();
    lines.truncate(total.saturating_sub(given));
    let mut bytes = 0;
    let mut items = Vec::new();
    while items.len() < PAGE_LINES && bytes < PAGE_BYTES {
        let Some(line) = lines.pop() else { break };
        let line = shown(line);
        bytes += line.text.len();
        items.push(line);
    }
    items.reverse();
    let given = given + items.len();
    Page {
        items,
        next: (given < total).then(|| given.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use pa_orchestra::contract::PastKind;

    use super::*;

    fn line(text: &str) -> PastLine {
        PastLine {
            at: None,
            kind: PastKind::Text,
            text: text.to_owned(),
        }
    }

    fn texts(page: &Page<PastLine>) -> Vec<&str> {
        page.items.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn a_conversation_pages_back_from_its_end_in_reading_order() {
        let lines: Vec<PastLine> = (0..150).map(|n| line(&n.to_string())).collect();
        let newest = page_back(lines.clone(), None);
        assert_eq!(texts(&newest).first(), Some(&"50"));
        assert_eq!(texts(&newest).last(), Some(&"149"));
        let older = page_back(lines, newest.next.as_deref());
        assert_eq!(older.items.len(), 50);
        assert_eq!(texts(&older).first(), Some(&"0"));
        assert_eq!(older.next, None);
    }

    #[test]
    fn long_lines_and_secrets_are_cut_and_hidden() {
        let page = page_back(vec![line(&"é".repeat(5000)), line("token=abc")], None);
        assert_eq!(page.items[0].text.chars().count(), LINE_CHARS + 1);
        assert_eq!(page.items[1].text, "token=[đã che]");
    }

    #[test]
    fn a_list_pages_forward() {
        let first = page(vec![1, 2, 3], None, 2);
        assert_eq!(
            (first.items, first.next.as_deref()),
            (vec![1, 2], Some("2"))
        );
        let rest = page(vec![1, 2, 3], Some("2"), 2);
        assert_eq!((rest.items, rest.next), (vec![3], None));
    }
}
