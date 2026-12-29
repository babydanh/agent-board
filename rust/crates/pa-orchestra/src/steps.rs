//! The steps of a worker's work: it writes them as a fenced `steps` block and writes the block again
//! whenever one is over. The user sees them on the job, not in the talk.

use crate::job::clip;
use crate::wire::{JobState, Step};

const OPEN: &str = "```steps";
const CLOSE: &str = "```";
const MAX_STEPS: usize = 12;
const MAX_STEP_BYTES: usize = 160;

/// The words without the blocks, and the steps of the last one. A block without steps stays as text.
pub(crate) fn take(text: &str) -> (String, Option<Vec<Step>>) {
    let mut found = None;
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        let body = &rest[at + OPEN.len()..];
        let (block, after) = body.split_once(CLOSE).unwrap_or((body, ""));
        let steps: Vec<Step> = block.lines().filter_map(step).take(MAX_STEPS).collect();
        if steps.is_empty() {
            shown.push_str(&rest[..rest.len() - after.len()]);
        } else {
            shown.push_str(&rest[..at]);
            found = Some(steps);
        }
        rest = after;
    }
    shown.push_str(rest);
    (shown.trim().to_owned(), found)
}

/// `[x] over`, `[>] under way`, `[ ] to come`; also as an item of a list.
fn step(line: &str) -> Option<Step> {
    let line = line.trim().trim_start_matches(['-', '*']).trim_start();
    let (mark, text) = line.strip_prefix('[')?.split_once(']')?;
    let state = match mark.trim() {
        "x" | "X" => JobState::Done,
        ">" => JobState::Run,
        "" => JobState::Wait,
        _ => return None,
    };
    let text = clip(&crate::redact::redact(text.trim()), MAX_STEP_BYTES);
    (!text.is_empty()).then_some(Step { text, state })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_block_counts_and_one_without_steps_stays_as_text() {
        let (shown, steps) =
            take("a\n```steps\n[ ] một\n```\nb\n```steps\n- [x] một\n[>] hai\n```");
        assert_eq!(shown.split_whitespace().collect::<Vec<_>>(), ["a", "b"]);
        let states: Vec<_> = steps.unwrap_or_default().iter().map(|s| s.state).collect();
        assert_eq!(states, [JobState::Done, JobState::Run]);
        let odd = "```steps\nkhông có dấu\n```";
        assert_eq!(take(odd), (odd.to_owned(), None));
    }

    #[test]
    fn a_block_cut_off_at_the_end_is_read_and_not_shown() {
        let (shown, steps) = take("a\n```steps\n[>] một");
        assert_eq!((shown.as_str(), steps.map_or(0, |all| all.len())), ("a", 1));
    }
}
