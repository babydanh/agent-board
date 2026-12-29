//! The choices a conductor offers in its last words instead of asking, read as the page reads them
//! (`webview-ui/src/company/canvas/richLines.ts`).

use crate::job::clip;
use crate::wire::AskOption;

const MAX_LABEL_BYTES: usize = 500;
const LETTERS: [char; 4] = ['A', 'B', 'C', 'D'];

/// What is asked, and the choices from A on; `None` when fewer than two are offered.
pub(crate) fn offered(text: &str) -> Option<(String, Vec<AskOption>)> {
    let mut options: Vec<AskOption> = Vec::new();
    let mut asked = "";
    let mut code = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") {
            code = !code;
        }
        if code || line.is_empty() {
            continue;
        }
        match choice(line) {
            Some(('A', label)) => options = vec![option('A', label)],
            Some((letter, label)) if LETTERS.get(options.len()) == Some(&letter) => {
                options.push(option(letter, label));
            }
            // Out of order: these are no choices of one question.
            Some(_) => options.clear(),
            None if options.is_empty() => asked = line,
            None => {}
        }
    }
    let asked = asked.trim_matches(['*', '#', ' ']).to_owned();
    (options.len() > 1).then_some((asked, options))
}

/// The letter a line offers a choice under, and its words.
fn choice(line: &str) -> Option<(char, &str)> {
    let line = ["- ", "* ", "• "]
        .iter()
        .find_map(|point| line.strip_prefix(point))
        .unwrap_or(line)
        .trim_start();
    let (bold, line) = match line.strip_prefix("**") {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let letter = line.chars().next().filter(|c| LETTERS.contains(c))?;
    let rest = line[1..].trim_start();
    rest.starts_with([':', '.', '(', '*']).then_some(())?;
    let mut rest = rest.trim_start_matches([':', '.']).trim_start();
    if bold {
        rest = rest
            .strip_prefix("**")
            .unwrap_or(rest)
            .trim_start_matches([':', '.', ' ']);
    }
    Some((letter, rest))
}

/// The choices named inside a question itself: "A this, B that, or C the other?".
pub(crate) fn inside(question: &str) -> Option<Vec<AskOption>> {
    if let Some((_, options)) = offered(question) {
        return Some(options);
    }
    let (asked, _) = question.rsplit_once('?')?;
    let mut starts: Vec<usize> = Vec::new();
    for (at, letter) in asked.char_indices() {
        let before = asked[..at].chars().next_back();
        let after = asked[at + letter.len_utf8()..].chars().next();
        let alone = before.is_none_or(|c| c.is_whitespace() || "(*".contains(c))
            && after.is_none_or(|c| c.is_whitespace() || ":.,;)*".contains(c));
        if alone && LETTERS.get(starts.len()) == Some(&letter) {
            starts.push(at);
        }
    }
    let ends = starts.iter().skip(1).copied().chain([asked.len()]);
    let options: Vec<AskOption> = starts
        .iter()
        .zip(ends)
        .zip(LETTERS)
        .map(|((start, end), letter)| option(letter, between(&asked[start + 1..end])))
        .collect();
    (options.len() > 1).then_some(options)
}

/// The words of one choice, without what joins it to the next.
fn between(words: &str) -> &str {
    const JOINTS: [&str; 3] = ["hay", "hoặc", "or"];
    let bare = |words: &'static str| move |c: char| c.is_whitespace() || words.contains(c);
    let mut words = words.trim_matches(bare(",;:.*"));
    for joint in JOINTS {
        // "A hay bản B": what stands there belongs to the next one.
        if words.split_whitespace().next() == Some(joint) {
            return "";
        }
        if let Some(rest) = words.strip_suffix(joint)
            && rest.ends_with(char::is_whitespace)
        {
            words = rest.trim_end_matches(bare(",;:.*"));
        }
    }
    words
}

fn option(letter: char, label: &str) -> AskOption {
    let label = clip(&label.replace("**", ""), MAX_LABEL_BYTES);
    AskOption {
        value: letter.to_string(),
        label: if label.is_empty() {
            letter.to_string()
        } else {
            format!("{letter}. {label}")
        },
        hint: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(text: &str) -> Vec<String> {
        let found = offered(text).map_or_else(Vec::new, |(_, options)| options);
        found.into_iter().map(|option| option.label).collect()
    }

    #[test]
    fn choices_are_read_however_they_are_marked() {
        let text = "Có hai cách.\n**Bạn chọn cách nào?**\n\nA. Sửa ngay (đề xuất)\nB. Để sau\n\nMình chờ bạn.";
        let (asked, options) = offered(text).unwrap();
        assert_eq!(asked, "Bạn chọn cách nào?");
        assert_eq!(options.len(), 2);
        assert_eq!(options[1].value, "B");
        for text in [
            "- **A**: một\n- **B**: hai",
            "**A. một**\n**B. hai**",
            "A: một\nB: hai",
        ] {
            assert_eq!(letters(text), ["A. một", "B. hai"], "{text}");
        }
        assert_eq!(
            letters("A (nhanh): một\nB (kỹ): hai"),
            ["A. (nhanh): một", "B. (kỹ): hai"]
        );
    }

    #[test]
    fn tc_page_01_choices_inside_a_question_are_read() {
        let labels = |text: &str| -> Vec<String> {
            let found = inside(text).unwrap_or_default();
            found.into_iter().map(|option| option.label).collect()
        };
        assert_eq!(
            labels(
                "Lấy hướng nào cho màn Trợ lý: A trò chuyện (đề xuất), B bàn lệnh, hay C giọng nói trước?"
            ),
            [
                "A. trò chuyện (đề xuất)",
                "B. bàn lệnh",
                "C. giọng nói trước"
            ]
        );
        assert_eq!(labels("Lấy A hay B?"), ["A", "B"]);
        assert_eq!(labels("Lấy bản A hay bản B?"), ["A", "B"]);
        assert_eq!(labels("Chọn kiểu A: gọn; hoặc B: đủ?"), ["A. gọn", "B. đủ"]);
        assert_eq!(labels("Lấy bản nào?\nA. Gọn\nB. Đủ"), ["A. Gọn", "B. Đủ"]);
        for text in [
            "",
            "Lấy bản nào?",
            "Vitamin A có đủ không?",
            "Lấy B hay A?",
            "Bản A có nút, bản B thì không.",
        ] {
            assert!(inside(text).is_none(), "{text}");
        }
    }

    #[test]
    fn plain_words_offer_nothing() {
        for text in [
            "",
            "A. chỉ một",
            "Bạn khoẻ không?",
            "```\nA. một\nB. hai\n```",
            "B. hai\nA. một",
            "API: xong\nBản đồ: xong",
        ] {
            assert!(offered(text).is_none(), "{text}");
        }
    }
}
