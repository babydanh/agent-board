//! The names a new session gets from its task (`taskSlug` of `projectSessionWorktree.ts` and
//! `agentName` of `newSession.ts`): NFKD, đ/Đ as d, the combining diacritics U+0300..=U+036F
//! dropped, lower case, and every other run of characters one dash.

use unicode_normalization::UnicodeNormalization;

/// The task as `[a-z0-9]` words joined by single dashes, no dash at either end.
fn words(task: &str) -> String {
    let mut slug = String::with_capacity(task.len());
    for ch in task.nfkd() {
        let ch = match ch {
            'đ' | 'Đ' => 'd',
            '\u{0300}'..='\u{036F}' => continue,
            other => other,
        };
        for ch in ch.to_lowercase() {
            if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
                slug.push(ch);
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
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
