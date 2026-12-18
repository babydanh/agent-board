//! `redactQuotaText`: scrubs anything token-shaped from text that may reach a
//! log or a reply, then caps its length.

use std::sync::LazyLock;

use regex::{NoExpand, Regex};

/// Default cap of a diagnostic, in UTF-16 units as `String.length` counts them.
pub(crate) const MESSAGE_MAX_LEN: usize = 400;
/// Cap of an account label.
pub(crate) const LABEL_MAX_LEN: usize = 64;

/// The patterns of `SECRET_PATTERNS` in `quotaService.ts`. JS `\b` and the
/// case-insensitive keywords are ASCII-only, so they are written `(?-u:\b)` /
/// `(?i-u:..)` here; `\s` stays Unicode, as in JS.
const SECRET_PATTERNS: [&str; 6] = [
    r"(?-u:\b)sk-[A-Za-z0-9_-]{8,}",
    r"(?-u:\b)(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,})(?-u:\b)",
    r"(?-u:\b)(?i-u:bearer)\s+[A-Za-z0-9._~+/-]{12,}=*",
    r#"(?-u:\b)(?i-u:(?:api[_-]?key|auth[_-]?token|access[_-]?token|refresh[_-]?token|client[_-]?secret))"?\s*[:=]\s*"?[^\s",}]{8,}"#,
    r"(?-u:\b)ey[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}(?-u:\b)",
    r"(?-u:\b)[A-Fa-f0-9]{40,}(?-u:\b)",
];

#[expect(
    clippy::expect_used,
    reason = "the patterns are literals checked by the tests below"
)]
static SECRETS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    SECRET_PATTERNS
        .iter()
        .map(|pattern| Regex::new(pattern).expect("secret pattern is valid"))
        .collect()
});

/// Scrubs token-shaped text, then keeps at most `max_len` UTF-16 units (an ellipsis marks the cut).
pub(crate) fn redact_quota_text(text: &str, max_len: usize) -> String {
    let mut redacted = text.to_owned();
    for pattern in SECRETS.iter() {
        redacted = pattern
            .replace_all(&redacted, NoExpand("[redacted]"))
            .into_owned();
    }
    truncate_utf16(&redacted, max_len)
}

/// The first `max_len` UTF-16 units (whole characters only) plus `…`, or the text as it is.
fn truncate_utf16(text: &str, max_len: usize) -> String {
    if text.encode_utf16().count() <= max_len {
        return text.to_owned();
    }
    let mut units = 0;
    let kept: String = text
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= max_len
        })
        .collect();
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redact(text: &str) -> String {
        redact_quota_text(text, MESSAGE_MAX_LEN)
    }

    #[test]
    fn redact_should_mask_an_sk_key() {
        assert_eq!(redact("key sk-abcdefgh12345 end"), "key [redacted] end");
    }

    #[test]
    fn redact_should_mask_a_github_token() {
        let text = format!("token ghp_{} x", "A".repeat(20));
        assert_eq!(redact(&text), "token [redacted] x");
    }

    #[test]
    fn redact_should_mask_a_bearer_header_in_any_case() {
        assert_eq!(
            redact("authorization: BEARER abcdefghijkl1234"),
            "authorization: [redacted]"
        );
    }

    #[test]
    fn redact_should_mask_a_key_value_pair() {
        assert_eq!(
            redact(r#"{"api_key": "abcdefgh1234", "x": 1}"#),
            r#"{"[redacted]", "x": 1}"#
        );
    }

    #[test]
    fn redact_should_mask_a_jwt() {
        assert_eq!(
            redact("t eyJhbGciOi.eyJzdWIiOi.abcdefghij end"),
            "t [redacted] end"
        );
    }

    #[test]
    fn redact_should_mask_a_long_hex_string() {
        let text = format!("id {} end", "ab12".repeat(10));
        assert_eq!(redact(&text), "id [redacted] end");
    }

    #[test]
    fn redact_should_keep_a_plain_diagnostic() {
        let text = "Quota command exited with code 2 and printed no JSON: boom";
        assert_eq!(redact(text), text);
    }

    #[test]
    fn redact_should_keep_a_masked_account_label() {
        assert_eq!(redact_quota_text("fa*", LABEL_MAX_LEN), "fa*");
    }

    #[test]
    fn redact_should_cut_a_long_message_with_an_ellipsis() {
        let out = redact(&"x".repeat(500));
        assert_eq!(out, format!("{}…", "x".repeat(400)));
    }

    #[test]
    fn redact_should_count_utf16_units_like_js_length() {
        // 3 emoji = 6 UTF-16 units: a cap of 4 keeps two of them.
        assert_eq!(redact_quota_text("😀😀😀", 4), "😀😀…");
    }

    #[test]
    fn redact_should_not_cut_a_text_exactly_at_the_cap() {
        assert_eq!(redact_quota_text("abcd", 4), "abcd");
    }
}
