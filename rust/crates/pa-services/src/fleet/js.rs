//! The JavaScript number and string semantics the fleet port relies on.

use crate::library::jsre::trim_js;

/// UTF-16 length, what JS `.length` counts.
pub(crate) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// JS `text.slice(0, max)` on UTF-16 units; a cut inside a surrogate pair keeps the pair out.
pub(crate) fn slice_utf16(text: &str, max: usize) -> &str {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return &text[..at];
        }
    }
    text
}

/// JS `Number(text)` for the decimal and hex forms tools print.
#[expect(
    clippy::cast_precision_loss,
    reason = "JS Number() rounds a big hex value the same way"
)]
pub(crate) fn number(text: &str) -> f64 {
    let text = trim_js(text);
    if text.is_empty() {
        return 0.0;
    }
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).map_or(f64::NAN, |value| value as f64);
    }
    let unsigned = text.trim_start_matches(['+', '-']);
    if unsigned == "Infinity" && text.len() - unsigned.len() <= 1 {
        return if text.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    // Rust also reads "inf" and "nan", which JS refuses.
    if text.len() - unsigned.len() > 1
        || unsigned
            .chars()
            .any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E')
    {
        return f64::NAN;
    }
    text.parse().unwrap_or(f64::NAN)
}

/// JS `Math.round`: halves go up.
pub(crate) fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}
