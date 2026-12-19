//! Framebuffer bounding and UTF-8 chunk decoding of the terminal plane (Node `boundFramebuffer`
//! of `companyTerminalGateway.ts` and the `StringDecoder` its `peek` relays output through).

use super::MAX_SNAPSHOT_BYTES;

/// Keeps the newest [`MAX_SNAPSHOT_BYTES`] of a framebuffer, because the tail is the part a
/// returning viewer needs and the scrollback head is the part it does not. The cut lands just
/// after the first newline of that tail, so the replay never opens inside an escape sequence or a
/// multi-byte character; a tail with no newline is kept whole.
#[must_use]
pub fn bound_framebuffer(bytes: &[u8]) -> &[u8] {
    if bytes.len() <= MAX_SNAPSHOT_BYTES {
        return bytes;
    }
    let tail = &bytes[bytes.len() - MAX_SNAPSHOT_BYTES..];
    tail.iter()
        .position(|&byte| byte == b'\n')
        .map_or(tail, |newline| &tail[newline + 1..])
}

/// Decodes PTY output chunks as UTF-8 without splitting a character across two chunks (Node
/// `StringDecoder('utf8')`): an incomplete trailing sequence waits for the next chunk, an invalid
/// one becomes U+FFFD.
#[derive(Debug, Default)]
pub struct Utf8ChunkDecoder {
    pending: Vec<u8>,
}

impl Utf8ChunkDecoder {
    /// A decoder with nothing pending.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Decodes one chunk; returns the text complete so far (possibly empty).
    pub fn write(&mut self, chunk: &[u8]) -> String {
        let mut bytes = std::mem::take(&mut self.pending);
        bytes.extend_from_slice(chunk);
        let mut text = String::new();
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let error = match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    break;
                }
                Err(error) => error,
            };
            let (valid, after) = rest.split_at(error.valid_up_to());
            text.push_str(&String::from_utf8_lossy(valid));
            let Some(invalid) = error.error_len() else {
                // A character cut by the chunk boundary: keep its bytes for the next chunk.
                self.pending = after.to_vec();
                break;
            };
            text.push('\u{FFFD}');
            rest = &after[invalid..];
        }
        text
    }
}
