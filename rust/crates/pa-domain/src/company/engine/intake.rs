//! Prompt intake: the grapheme-safe preview (`buildPreview`) and the fragment split
//! (`fragmentPrompt` of `promptIntake.ts`).

use std::collections::BTreeSet;

use pa_protocol::messages::PromptFragment;

use super::IdSource;
use crate::company::session_files::js_trim;

/// Graphemes a stored prompt preview keeps.
pub const PREVIEW_MAX_GRAPHEMES: usize = 240;

const ZWJ: char = '\u{200D}';

/// JavaScript's `\s`: Rust's whitespace minus U+0085, plus U+FEFF.
fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// Characters that never start a cluster: combining marks of the common blocks, joiners,
/// variation selectors, emoji skin tones and tag characters.
fn is_extend(c: char) -> bool {
    matches!(u32::from(c),
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2
        | 0x05C4..=0x05C5 | 0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670
        | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8 | 0x06EA..=0x06ED
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x1AB0..=0x1AFF
        | 0x1DC0..=0x1DFF | 0x200C..=0x200D | 0x20D0..=0x20FF | 0x302A..=0x302F
        | 0x3099..=0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x1F3FB..=0x1F3FF
        | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
}

/// Extended pictographic characters, the ones a ZWJ joins into one emoji.
fn is_pictographic(c: char) -> bool {
    matches!(u32::from(c),
        0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x2199 | 0x21A9..=0x21AA
        | 0x231A..=0x23FF | 0x24C2 | 0x25AA..=0x27BF | 0x2934..=0x2935 | 0x2B05..=0x2B55
        | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x1F000..=0x1F1E5 | 0x1F200..=0x1FAFF
        | 0x1FC00..=0x1FFFD)
}

fn is_regional_indicator(c: char) -> bool {
    matches!(u32::from(c), 0x1F1E6..=0x1F1FF)
}

/// `Grapheme_Cluster_Break=Control` (GB4/5): Rust's `is_control` (Cc) plus the line and paragraph
/// separators and the format and default-ignorable characters that are neither Extend nor
/// Prepend (soft hyphen, ZWSP, bidi marks, BOM, ...).
fn is_control(c: char) -> bool {
    c.is_control()
        || matches!(u32::from(c),
            0x00AD | 0x061C | 0x180E | 0x200B | 0x200E..=0x200F | 0x2028..=0x202E
            | 0x2060..=0x206F | 0xFEFF | 0xFFF0..=0xFFFB | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE001F
            | 0xE0080..=0xE00FF | 0xE01F0..=0xE0FFF)
}

/// Hangul syllable types (`Hangul_Syllable_Type`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Jamo {
    L,
    V,
    T,
    Lv,
    Lvt,
}

fn jamo(c: char) -> Option<Jamo> {
    match u32::from(c) {
        0x1100..=0x115F | 0xA960..=0xA97C => Some(Jamo::L),
        0x1160..=0x11A7 | 0xD7B0..=0xD7C6 => Some(Jamo::V),
        0x11A8..=0x11FF | 0xD7CB..=0xD7FB => Some(Jamo::T),
        syllable @ 0xAC00..=0xD7A3 if (syllable - 0xAC00) % 28 == 0 => Some(Jamo::Lv),
        0xAC00..=0xD7A3 => Some(Jamo::Lvt),
        _ => None,
    }
}

/// GB6-8: `L × (L | V | LV | LVT)`, `(LV | V) × (V | T)`, `(LVT | T) × T`.
fn joins_hangul(previous: char, next: char) -> bool {
    use Jamo::{L, Lv, Lvt, T, V};
    matches!(
        (jamo(previous), jamo(next)),
        (Some(L), Some(L | V | Lv | Lvt)) | (Some(Lv | V), Some(V | T)) | (Some(Lvt | T), Some(T))
    )
}

/// Whether `next` continues the cluster that ends with `previous` (`flags` regional indicators
/// already in it; `emoji_zwj`: the cluster ends with an extended pictographic, extends, ZWJ).
fn continues(previous: char, next: char, flags: usize, emoji_zwj: bool) -> bool {
    is_extend(next)
        || (emoji_zwj && is_pictographic(next))
        || (is_regional_indicator(previous) && is_regional_indicator(next) && flags % 2 == 1)
        || joins_hangul(previous, next)
}

/// Extended grapheme clusters, approximated (see the module Decisions): CR LF, combining marks,
/// ZWJ emoji sequences (GB11), skin tones, variation selectors, tags, flag pairs and Hangul
/// syllables stay whole; a control (GB4/5) is always a cluster of its own.
pub(super) fn graphemes(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let mut chars = rest.char_indices();
        let (_, first) = chars.next()?;
        let mut end = first.len_utf8();
        if first == '\r' && rest[end..].starts_with('\n') {
            end += 1;
        } else if !is_control(first) {
            let mut previous = first;
            let mut flags = usize::from(is_regional_indicator(first));
            // GB11 state: the cluster so far is an extended pictographic and extends.
            let mut emoji = is_pictographic(first);
            let mut emoji_zwj = false;
            for (index, next) in chars {
                if !continues(previous, next, flags, emoji_zwj) {
                    break;
                }
                flags += usize::from(is_regional_indicator(next));
                emoji_zwj = emoji && next == ZWJ;
                emoji = next != ZWJ && (is_pictographic(next) || (emoji && is_extend(next)));
                previous = next;
                end = index + next.len_utf8();
            }
        }
        let (cluster, tail) = rest.split_at(end);
        rest = tail;
        Some(cluster)
    })
}

/// `buildPreview`: the first `limit` graphemes, so a cut never leaves half an emoji behind.
#[must_use]
pub fn build_preview(text: &str, limit: usize) -> String {
    graphemes(text).take(limit).collect()
}

/// The opening or closing marker of a code fence: optional spaces or tabs, then a run of at
/// least three backticks or three tildes (the run and its character are returned).
fn fence_marker(line: &str) -> Option<(char, usize)> {
    let rest = line.trim_start_matches([' ', '\t']);
    let marker = rest
        .chars()
        .next()
        .filter(|c| matches!(c, '\u{60}' | '~'))?;
    let length = rest.chars().take_while(|c| *c == marker).count();
    (length >= 3).then_some((marker, length))
}

/// `^[\t ]*(?:\d+[.)]|[-*+])[\t ]+\S`.
fn is_list_item(line: &str) -> bool {
    let rest = line.trim_start_matches([' ', '\t']);
    let after_marker = if let Some(after) = rest.strip_prefix(['-', '*', '+']) {
        after
    } else {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        match rest[digits..].strip_prefix(['.', ')']) {
            Some(after) if digits > 0 => after,
            _ => return false,
        }
    };
    let text = after_marker.trim_start_matches([' ', '\t']);
    text.len() < after_marker.len() && text.chars().next().is_some_and(|c| !is_js_space(c))
}

fn utf16_offset(units: usize) -> i64 {
    i64::try_from(units).unwrap_or(i64::MAX)
}

/// `fragmentPrompt`: split at paragraph and list-item boundaries outside code fences, without
/// dropping a character. Offsets are UTF-16 code units, as consumers slice with `String.slice`.
pub fn fragment_prompt(text: &str, ids: &mut impl IdSource) -> Vec<PromptFragment> {
    let total: usize = text.chars().map(char::len_utf16).sum();
    let mut starts = BTreeSet::from([0, total]);
    let mut fence: Option<(char, usize)> = None;
    let mut previous_blank = false;
    let mut line_start = 0;
    for piece in text.split_inclusive('\n') {
        let line = piece.strip_suffix('\n').unwrap_or(piece);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let found = fence_marker(line);
        if let Some((marker, length)) = fence {
            if found.is_some_and(|(m, l)| m == marker && l >= length) {
                fence = None;
            }
        } else if found.is_some() {
            fence = found;
        } else if line_start > 0
            && (is_list_item(line) || (previous_blank && !js_trim(line).is_empty()))
        {
            starts.insert(line_start);
        }
        previous_blank = js_trim(line).is_empty();
        line_start += piece.chars().map(char::len_utf16).sum::<usize>();
    }
    let boundaries: Vec<usize> = starts.into_iter().collect();
    let mut fragments = Vec::new();
    for pair in boundaries.windows(2) {
        fragments.push(PromptFragment {
            id: ids.next_id(),
            start: utf16_offset(pair[0]),
            end: utf16_offset(pair[1]),
            ordinal: utf16_offset(fragments.len()),
        });
    }
    fragments
}
