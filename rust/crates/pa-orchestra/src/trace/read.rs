//! Reads the trace files from their ends. Every line of a file is later than the one before, so a
//! place in time is found by halving, and several files are put in one order by their newest lines.

use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Record, files};
use crate::contract::Page;
use crate::contract::trace::{Line, Output};

/// Lines of a page.
const PAGE: usize = 50;
/// Text of a page; it stays well under what a message may hold.
const PAGE_BYTES: usize = 64 * 1024;
/// What one request may read and how long; the page is short then, and the next one goes on.
const MAX_SCAN: usize = 16 * 1024 * 1024;
const MAX_TIME: Duration = Duration::from_millis(400);
/// Read from a file at once.
const PIECE: usize = 32 * 1024;
/// Longer than any line that was written whole.
const MAX_LINE: usize = 1024 * 1024;
/// Enough of a line to hold its time.
const START: usize = 256;

/// Whose files, and which of their lines.
#[derive(Debug, Default)]
pub(crate) struct Wanted {
    /// Id and name.
    pub owners: Vec<(String, String)>,
    /// All of them, in lower case.
    pub words: Vec<String>,
    pub failed: bool,
    pub after: Option<After>,
}

/// The last line a page went past: its time and whose it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct After {
    at: i64,
    owner: String,
}

impl After {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (owner, at) = text.split_once(':')?;
        Some(Self {
            at: at.parse().ok()?,
            owner: owner.to_owned(),
        })
    }

    /// The first moment of `owner` that a page went past already.
    fn limit(&self, owner: &str) -> i64 {
        // Of one moment, the later name comes first.
        self.at
            .saturating_add(i64::from(owner < self.owner.as_str()))
    }
}

/// The next lines, the newest first.
pub(crate) fn list(folder: &Path, mut wanted: Wanted) -> Page<Line> {
    wanted.owners.sort();
    let mut heads: Vec<Option<Head>> = Vec::new();
    let mut readers: Vec<Back> = Vec::new();
    let mut order = BinaryHeap::new();
    for (at, (owner, _)) in wanted.owners.iter().enumerate() {
        let limit = wanted.after.as_ref().map(|after| after.limit(owner));
        let mut reader = Back::new(files(folder, owner), limit.unwrap_or(i64::MAX));
        let head = reader.next().map(|found| Head::new(found, &wanted));
        order.extend(head.as_ref().map(|head| (head.at, at)));
        heads.push(head);
        readers.push(reader);
    }
    let (started, mut scanned, mut bytes) = (Instant::now(), 0, 0);
    let mut page = Page {
        items: Vec::new(),
        next: None,
    };
    let mut past = None;
    while let Some((at, of)) = order.pop() {
        let full = page.items.len() >= PAGE || bytes >= PAGE_BYTES;
        let enough = scanned >= MAX_SCAN || started.elapsed() >= MAX_TIME;
        if past.is_some() && (full || enough) {
            page.next = past;
            return page;
        }
        let (owner, who) = &wanted.owners[of];
        past = Some(format!("{owner}:{at}"));
        if let Some(head) = heads[of].take() {
            scanned += head.size;
            if let Some(record) = head.found {
                bytes += record.what.len();
                page.items.push(line(record, owner, who));
            }
        }
        heads[of] = readers[of].next().map(|found| Head::new(found, &wanted));
        order.extend(heads[of].as_ref().map(|head| (head.at, of)));
    }
    page
}

fn line(record: Record, owner: &str, who: &str) -> Line {
    Line {
        id: format!("{owner}:{}", record.id),
        at: record.at,
        owner: owner.to_owned(),
        who: who.to_owned(),
        job: record.job,
        tool: record.tool,
        what: record.what,
        folder: Some(record.folder).filter(|folder| !folder.is_empty()),
        exit: record.exit,
        failed: record.failed,
        ms: record.ms,
        lines: record.lines,
    }
}

/// The newest line of a file that is not given yet.
struct Head {
    at: i64,
    size: usize,
    /// Without its output; `None` when it is not asked for.
    found: Option<Record>,
}

impl Head {
    fn new((mut record, size): (Record, usize), wanted: &Wanted) -> Self {
        let at = record.at;
        let fits = (!wanted.failed || record.failed) && has_all(&record, &wanted.words);
        // Many of these may be held at once.
        record.output = String::new();
        Self {
            at,
            size,
            found: fits.then_some(record),
        }
    }
}

fn has_all(record: &Record, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let what = record.what.to_lowercase();
    let mut missing = words.iter().filter(|word| !what.contains(*word)).peekable();
    if missing.peek().is_none() {
        return true;
    }
    let output = record.output.to_lowercase();
    missing.all(|word| output.contains(word))
}

/// The lines of a conductor from before `limit` backwards, first of its file, then of the old one.
struct Back {
    /// Not opened yet, the newest last.
    paths: Vec<PathBuf>,
    limit: i64,
    file: Option<File>,
    /// What lies before this is not read.
    from: u64,
    read: Vec<u8>,
}

impl Back {
    fn new([new, old]: [PathBuf; 2], limit: i64) -> Self {
        Self {
            paths: vec![old, new],
            limit,
            file: None,
            from: 0,
            read: Vec::new(),
        }
    }

    /// The next whole line, and its size. A file that cannot be read has none.
    fn next(&mut self) -> Option<(Record, usize)> {
        loop {
            let line = self.line().ok().flatten();
            let Some(line) = line else {
                self.open_next()?;
                continue;
            };
            let record = serde_json::from_slice::<Record>(&line).ok();
            // The file may have become the old one meanwhile: nothing is given twice.
            if let Some(record) = record.filter(|record| record.at < self.limit) {
                self.limit = record.at;
                return Some((record, line.len()));
            }
        }
    }

    /// `None` once there is no other.
    fn open_next(&mut self) -> Option<()> {
        let path = self.paths.pop()?;
        self.read.clear();
        self.file = File::open(path).ok();
        let place = self.file.as_mut().map(|file| place(file, self.limit));
        self.from = place.and_then(Result::ok).unwrap_or(0);
        Some(())
    }

    fn line(&mut self) -> io::Result<Option<Vec<u8>>> {
        // Of the bytes read, the last is the end of a line that was given or is being read.
        let mut looked = 0;
        loop {
            let new = self.read.len() - looked;
            if let Some(end) = self.read[..new].iter().rposition(|byte| *byte == b'\n') {
                let line = self.read.split_off(end + 1);
                self.read.pop();
                if line.is_empty() {
                    looked = 0;
                    continue;
                }
                return Ok(Some(line));
            }
            looked = self.read.len();
            if looked > MAX_LINE {
                self.read.clear();
                looked = 0;
            }
            let Some(file) = self.file.as_mut().filter(|_| self.from > 0) else {
                self.file = None;
                let line = std::mem::take(&mut self.read);
                return Ok((!line.is_empty()).then_some(line));
            };
            let piece = self.from.min(PIECE as u64);
            self.from -= piece;
            file.seek(SeekFrom::Start(self.from))?;
            let mut before = Vec::with_capacity(PIECE + looked);
            file.take(piece).read_to_end(&mut before)?;
            before.append(&mut self.read);
            self.read = before;
        }
    }
}

/// Where the lines from `limit` on begin.
fn place(file: &mut File, limit: i64) -> io::Result<u64> {
    let size = file.metadata()?.len();
    if limit == i64::MAX {
        return Ok(size);
    }
    let mut lines = BufReader::new(file);
    // All before `low` is older, and no line that starts from `high` on is.
    let (mut low, mut high) = (0, size);
    while low < high {
        let middle = low.midpoint(high);
        match line_from(&mut lines, middle, high)? {
            Some((at, end)) if at < limit => low = end,
            _ => high = middle,
        }
    }
    Ok(low)
}

/// The time and the end of the first good line that starts at `from` or later, but before `to`.
fn line_from(
    lines: &mut BufReader<&mut File>,
    from: u64,
    to: u64,
) -> io::Result<Option<(i64, u64)>> {
    let mut start = from;
    lines.seek(SeekFrom::Start(from.saturating_sub(1)))?;
    if from > 0 {
        start = from - 1 + lines.skip_until(b'\n')? as u64;
    }
    while start < to {
        let mut head = Vec::with_capacity(START);
        let mut size = lines.take(START as u64).read_until(b'\n', &mut head)?;
        if size == 0 {
            return Ok(None);
        }
        if head.last() != Some(&b'\n') {
            size += lines.skip_until(b'\n')?;
        }
        let end = start + size as u64;
        if let Some(at) = time_of(&head) {
            return Ok(Some((at, end)));
        }
        start = end;
    }
    Ok(None)
}

/// The time in the start of a line.
fn time_of(head: &[u8]) -> Option<i64> {
    const AT: &[u8] = b"\",\"at\":";
    if !head.starts_with(b"{\"id\":\"") {
        return None;
    }
    let from = head.windows(AT.len()).position(|part| part == AT)? + AT.len();
    let digits: Vec<u8> = head[from..]
        .iter()
        .copied()
        .take_while(u8::is_ascii_digit)
        .collect();
    String::from_utf8(digits).ok()?.parse().ok()
}

/// When the last line of a file is of.
pub(super) fn last_at(path: &Path) -> Option<i64> {
    let none = PathBuf::new();
    let mut lines = Back::new([path.to_owned(), none], i64::MAX);
    lines.next().map(|(record, _)| record.at)
}

/// The output of a call of `owner`; `None` when it is not over or no longer kept.
pub(crate) fn output(folder: &Path, owner: &str, key: &str) -> Option<Output> {
    // It ended after it started, which is what its key begins with.
    let started: i64 = key.split_once('-')?.0.parse().ok()?;
    let found = files(folder, owner)
        .iter()
        .find_map(|path| find(path, started, key).ok().flatten())?;
    Some(Output {
        output: found.output,
        cut: found.cut,
    })
}

fn find(path: &Path, started: i64, key: &str) -> io::Result<Option<Record>> {
    let mut file = File::open(path)?;
    let from = place(&mut file, started)?;
    file.seek(SeekFrom::Start(from))?;
    let mut lines = BufReader::with_capacity(PIECE, file);
    let start = format!("{{\"id\":{},", serde_json::to_string(key)?);
    let mut line = Vec::new();
    while lines.read_until(b'\n', &mut line)? > 0 {
        if line.starts_with(start.as_bytes()) {
            return Ok(serde_json::from_slice(&line).ok());
        }
        line.clear();
    }
    Ok(None)
}
