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

fn option(letter: char, label: &str) -> AskOption {
    let label = clip(&label.replace("**", ""), MAX_LABEL_BYTES);
    AskOption {
        value: letter.to_string(),
        label: format!("{letter}. {label}"),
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
