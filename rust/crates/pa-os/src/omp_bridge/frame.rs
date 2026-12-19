//! Newline-delimited frames off the pipe, as Node's `FrameReader` splits them: a line above the
//! 256 KiB cap is dropped whole and the reader resynchronizes on the next newline, so one
//! oversized frame costs one frame, never the channel.

use super::MAX_FRAME_BYTES;

/// Why a line was not a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameFault {
    /// Above the cap (whole line, or a partial line that already is).
    TooLarge,
}

/// One complete line, or why it was dropped.
pub(crate) type FrameItem = Result<String, FrameFault>;

/// Splits a byte stream into lines.
#[derive(Default)]
pub(crate) struct FrameReader {
    buffer: Vec<u8>,
    /// True while discarding the tail of an oversized frame.
    discarding: bool,
}

impl FrameReader {
    /// Feeds one chunk; returns the complete lines it finished, in order (empty lines skipped).
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<FrameItem> {
        self.buffer.extend_from_slice(chunk);
        let mut items = Vec::new();
        while let Some(newline) = self.buffer.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=newline).take(newline).collect();
            if self.discarding {
                self.discarding = false;
                continue;
            }
            // Node decodes with a StringDecoder, so invalid UTF-8 becomes U+FFFD before the
            // cap is charged against the decoded line.
            let text = String::from_utf8_lossy(&line).into_owned();
            if text.is_empty() {
                continue;
            }
            if text.len() > MAX_FRAME_BYTES {
                items.push(Err(FrameFault::TooLarge));
                continue;
            }
            items.push(Ok(text));
        }
        // No newline yet: a partial frame is charged against the cap so an endless line
        // cannot grow without bound.
        if self.buffer.len() > MAX_FRAME_BYTES {
            items.push(Err(FrameFault::TooLarge));
            self.buffer.clear();
            self.discarding = true;
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameFault, FrameReader, MAX_FRAME_BYTES};

    #[test]
    fn lines_split_across_chunks_come_out_whole_and_in_order() {
        let mut reader = FrameReader::default();
        assert_eq!(reader.push(b"{\"a\""), Vec::new());
        let items = reader.push(b":1}\n\n{\"b\":2}\n");
        assert_eq!(
            items,
            vec![Ok("{\"a\":1}".to_owned()), Ok("{\"b\":2}".to_owned())]
        );
    }

    #[test]
    fn an_oversized_partial_line_is_dropped_and_the_next_line_is_read() {
        let mut reader = FrameReader::default();
        let big = vec![b'x'; MAX_FRAME_BYTES + 1];
        assert_eq!(reader.push(&big), vec![Err(FrameFault::TooLarge)]);
        let items = reader.push(b"tail of the big one\n{\"ok\":true}\n");
        assert_eq!(items, vec![Ok("{\"ok\":true}".to_owned())]);
    }

    #[test]
    fn an_oversized_complete_line_costs_only_itself() {
        let mut reader = FrameReader::default();
        let mut chunk = vec![b'y'; MAX_FRAME_BYTES + 1];
        chunk.extend_from_slice(b"\n{}\n");
        assert_eq!(
            reader.push(&chunk),
            vec![Err(FrameFault::TooLarge), Ok("{}".to_owned())]
        );
    }
}
