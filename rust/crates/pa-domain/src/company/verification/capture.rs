//! `createCapture`: keep at most `limit` bytes but keep draining.

/// A bounded capture of one output stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputCapture {
    limit: usize,
    kept: Vec<u8>,
    dropped: u64,
}

impl OutputCapture {
    /// An empty capture keeping at most `limit` bytes.
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            kept: Vec::new(),
            dropped: 0,
        }
    }

    /// Keep what fits, count and discard the rest. The host keeps calling this for every chunk:
    /// a capture that stopped reading would fill the pipe and wedge the child until its timeout.
    pub fn push(&mut self, chunk: &[u8]) {
        let room = self.limit.saturating_sub(self.kept.len());
        let taken = chunk.len().min(room);
        self.kept.extend_from_slice(&chunk[..taken]);
        self.dropped += (chunk.len() - taken) as u64;
    }

    /// The kept bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.kept
    }

    /// Bytes discarded over the limit.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}
