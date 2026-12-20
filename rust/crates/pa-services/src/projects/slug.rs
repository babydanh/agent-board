//! The names a new session gets from its task (`taskSlug` of `projectSessionWorktree.ts` and
//! `agentName` of `newSession.ts`): NFKD, the diacritics dropped, đ as d, lower case, and every
//! other run of characters one dash.

/// Latin-1 letters U+00C0..=U+00FF as NFKD leaves their base letter; `-` where none is ASCII.
const LATIN1: &str = "aaaaaa-ceeeeiiii-nooooo--uuuuy--aaaaaa-ceeeeiiii-nooooo--uuuuy-y";
/// Latin Extended-A U+0100..=U+017F likewise (đ/Đ as `d`, as the slug replaces them).
const LATIN_EXT_A: &str = "aaaaaaccccccccddddeeeeeeeeeegggggggghh--iiiiiiiii---jjkk-llllll----nnnnnn---oooooo--rrrrrrsssssssstttt--uuuuuuuuuuuuwwyyyzzzzzzs";

/// Vietnamese letters of Latin Extended Additional (U+1EA0..=U+1EF9), by base letter.
const VIETNAMESE: [(u32, u32, char); 6] = [
    (0x1EA0, 0x1EB7, 'a'),
    (0x1EB8, 0x1EC7, 'e'),
    (0x1EC8, 0x1ECB, 'i'),
    (0x1ECC, 0x1EE3, 'o'),
    (0x1EE4, 0x1EF1, 'u'),
    (0x1EF2, 0x1EF9, 'y'),
];

/// What NFKD and the diacritic strip turn one character into, lower case; `None` drops it.
fn fold(ch: char, out: &mut String) {
    let code = u32::from(ch);
    let table = |table: &str, start: u32| {
        let index = usize::try_from(code - start).unwrap_or(usize::MAX);
        table.as_bytes().get(index).map(|byte| char::from(*byte))
    };
    let mapped = match code {
        // Combining diacritical marks: what NFKD splits off.
        0x0300..=0x036F => return,
        0x00C0..=0x00FF => table(LATIN1, 0x00C0),
        0x0100..=0x017F => table(LATIN_EXT_A, 0x0100),
        0x01A0 | 0x01A1 => Some('o'),
        0x01AF | 0x01B0 => Some('u'),
        0x1EA0..=0x1EF9 => VIETNAMESE
            .iter()
            .find(|(from, to, _)| (*from..=*to).contains(&code))
            .map(|(_, _, base)| *base),
        // Fullwidth ASCII: NFKD gives the ASCII character.
        0xFF01..=0xFF5E => char::from_u32(code - 0xFEE0),
        _ => Some(ch),
    };
    match (code, mapped) {
        (0x0132 | 0x0133, _) => out.push_str("ij"),
        (0x013F | 0x0140, _) => out.push_str("l-"),
        (0x0149, _) => out.push_str("-n"),
        (_, Some(mapped)) => out.extend(mapped.to_lowercase()),
        (_, None) => out.push(ch),
    }
}

/// The task as `[a-z0-9]` words joined by single dashes, no dash at either end.
fn words(task: &str) -> String {
    let mut folded = String::with_capacity(task.len());
    for ch in task.chars() {
        fold(ch, &mut folded);
    }
    let mut slug = String::with_capacity(folded.len());
    for ch in folded.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            slug.push(ch);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

/// The first `max` characters of an ASCII slug, without the dashes the cut leaves at its end.
fn cut(slug: &str, max: usize) -> String {
    slug.get(..max)
        .unwrap_or(slug)
        .trim_end_matches('-')
        .to_owned()
}

/// `taskSlug`: a worktree's folder name, at most 60 characters; `viec-moi` when nothing is left.
pub(crate) fn task_slug(task: &str) -> String {
    let slug = cut(&words(task), 60);
    if slug.is_empty() {
        "viec-moi".to_owned()
    } else {
        slug
    }
}

/// `agentName`: a herdr agent name, the engine then the task's first words, at most 32 characters.
pub(crate) fn agent_name(engine: &str, task: &str) -> String {
    cut(&format!("{engine}-{}", words(task)), 32)
}
