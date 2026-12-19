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
        // Lines are read in place from `start` and the buffer is shifted once at the end, so a
        // chunk of many short lines costs its length, not its length squared.
        let mut start = 0;
        while let Some(offset) = self.buffer[start..].iter().position(|&byte| byte == b'\n') {
            let line = &self.buffer[start..start + offset];
            start += offset + 1;
            if self.discarding {
                self.discarding = false;
                continue;
            }
            // Node decodes with a StringDecoder, so invalid UTF-8 becomes U+FFFD before the
            // cap is charged against the decoded line.
            let text = String::from_utf8_lossy(line).into_owned();
            if text.is_empty() {
                continue;
            }
            if text.len() > MAX_FRAME_BYTES {
                items.push(Err(FrameFault::TooLarge));
                continue;
            }
            items.push(Ok(text));
        }
        self.buffer.drain(..start);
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
    use std::time::{Duration, Instant};

    use super::{FrameFault, FrameReader, MAX_FRAME_BYTES};

    #[test]
    fn a_flood_of_empty_lines_is_split_in_linear_time() {
        // Removing each line from the front of the buffer moved the rest every time: a MiB of
        // newlines took minutes. Linear work takes milliseconds; the bound is wide on purpose.
        let mut reader = FrameReader::default();
        let mut chunk = vec![b'\n'; 1 << 20];
        chunk.extend_from_slice(b"{\"a\":1}\n");
        let started = Instant::now();
        let items = reader.push(&chunk);
        let fast = started.elapsed() < Duration::from_secs(2);
        assert_eq!((items, fast), (vec![Ok("{\"a\":1}".to_owned())], true));
    }

    #[test]
    fn a_partial_line_after_complete_ones_waits_for_its_end() {
        let mut reader = FrameReader::default();
        assert_eq!(
            reader.push(b"{\"a\":1}\n{\"b\""),
            vec![Ok("{\"a\":1}".to_owned())]
        );
        assert_eq!(reader.push(b":2}\n"), vec![Ok("{\"b\":2}".to_owned())]);
    }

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
