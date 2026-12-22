//! Bounded readers of a child's output: a streaming UTF-8 decoder, a line splitter and a capped
//! text capture (ports of `createLineSplitter` and `createTextCapture` in `claudeProcess.ts`).

/// Streaming UTF-8 decoder: a character split across two chunks is joined; an invalid byte, and an
/// unfinished character at the end, read as U+FFFD (Node's `StringDecoder`).
#[derive(Debug, Default)]
pub struct Utf8Decoder {
    carry: Vec<u8>,
}

impl Utf8Decoder {
    /// Decodes `bytes` after what an earlier chunk left unfinished.
    pub fn write(&mut self, bytes: &[u8]) -> String {
        self.carry.extend_from_slice(bytes);
        let mut out = String::new();
        let mut start = 0;
        while start < self.carry.len() {
            match std::str::from_utf8(&self.carry[start..]) {
                Ok(valid) => {
                    out.push_str(valid);
                    start = self.carry.len();
                }
                Err(error) => {
                    let valid_end = start + error.valid_up_to();
                    out.push_str(&String::from_utf8_lossy(&self.carry[start..valid_end]));
                    start = valid_end;
                    match error.error_len() {
                        Some(invalid) => {
                            out.push('\u{fffd}');
                            start += invalid;
                        }
                        None => break,
                    }
                }
            }
        }
        self.carry.drain(..start);
        out
    }

    /// The unfinished character at the end of the stream, as U+FFFD (empty when none).
    pub fn finish(&mut self) -> String {
        if self.carry.is_empty() {
            return String::new();
        }
        self.carry.clear();
        "\u{fffd}".to_owned()
    }
}

/// Splits a byte stream into lines without their `\n`. A line longer than the limit (counted in
/// UTF-16 units, as Node's `String.length`) is dropped whole, so memory stays bounded.
#[derive(Debug)]
pub struct LineSplitter {
    max_units: usize,
    decoder: Utf8Decoder,
    pending: String,
    pending_units: usize,
    discarding: bool,
}

impl LineSplitter {
    /// A splitter that drops lines over `max_units` UTF-16 units.
    #[must_use]
    pub fn new(max_units: usize) -> Self {
        Self {
            max_units,
            decoder: Utf8Decoder::default(),
            pending: String::new(),
            pending_units: 0,
            discarding: false,
        }
    }

    /// The lines completed by `bytes`.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let text = self.decoder.write(bytes);
        let mut lines = Vec::new();
        self.feed(&text, &mut lines);
        lines
    }

    /// The final line that had no newline, then a reset.
    pub fn end(&mut self) -> Vec<String> {
        let tail = self.decoder.finish();
        let mut lines = Vec::new();
        self.feed(&tail, &mut lines);
        if !self.discarding && !self.pending.is_empty() {
            lines.push(std::mem::take(&mut self.pending));
        }
        self.pending.clear();
        self.pending_units = 0;
        self.discarding = false;
        lines
    }

    fn append(&mut self, text: &str) {
        self.pending.push_str(text);
        self.pending_units += text.encode_utf16().count();
    }

    fn feed(&mut self, text: &str, lines: &mut Vec<String>) {
        let mut start = 0;
        while let Some(offset) = text[start..].find('\n') {
            let newline = start + offset;
            if !self.discarding {
                self.append(&text[start..newline]);
                if self.pending_units <= self.max_units {
                    lines.push(std::mem::take(&mut self.pending));
                }
            }
            self.pending.clear();
            self.pending_units = 0;
            self.discarding = false;
            start = newline + 1;
        }
        if self.discarding {
            return;
        }
        self.append(&text[start..]);
        if self.pending_units > self.max_units {
            self.pending.clear();
            self.pending_units = 0;
            self.discarding = true;
        }
    }
}

/// Decoded text kept from one stream, up to a byte cap; bytes past the cap are dropped.
#[derive(Debug)]
pub struct TextCapture {
    max_bytes: usize,
    bytes: usize,
    decoder: Utf8Decoder,
    kept: String,
}

impl TextCapture {
    /// A capture that keeps at most `max_bytes` of input.
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            bytes: 0,
            decoder: Utf8Decoder::default(),
            kept: String::new(),
        }
    }

    /// Adds a chunk; false when bytes past the cap were dropped.
    pub fn push(&mut self, chunk: &[u8]) -> bool {
        let room = self.max_bytes - self.bytes;
        if chunk.len() <= room {
            self.bytes += chunk.len();
            self.kept.push_str(&self.decoder.write(chunk));
            return true;
        }
        if room > 0 {
            self.bytes += room;
            self.kept.push_str(&self.decoder.write(&chunk[..room]));
        }
        false
    }

    /// Everything kept so far, decoded.
    pub fn text(&mut self) -> String {
        let tail = self.decoder.finish();
        self.kept.push_str(&tail);
        self.kept.clone()
    }
}
