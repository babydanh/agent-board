//! What every conductor and worker ran, whole: one file for each beside `orchestra.json`, a line
//! for each call that ended. Lines are only ever added, by [`Writer`]; a full file becomes the old
//! one and the old one before it goes. [`read`] answers the page from them, a piece at a time.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;

use crate::redact::{HIDDEN, redact};

pub(crate) mod read;

/// Bytes kept of one output.
const MAX_OUTPUT: usize = 64 * 1024;
/// Bytes kept of what was run.
const MAX_WHAT: usize = 16 * 1024;
/// Room for the words that say what was left out.
const MARK: usize = 48;
const MAX_FILE: u64 = 20 * 1024 * 1024;
/// Bytes that may wait for a slow disk; what comes on top is counted and left out.
const MAX_WAITING: usize = 32 * 1024 * 1024;
/// Most read of an output that has a file of its own; of a longer one, its two ends.
const MAX_OWN_FILE: u64 = 8 * 1024 * 1024;
/// Commands come in quick succession: those of this long are written in one go.
const GATHER: Duration = Duration::from_millis(100);
/// How long a reader waits for what was just handed over.
const CATCH_UP: u32 = 30;
const CATCH_UP_STEP: Duration = Duration::from_millis(10);

/// A call that ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ran {
    /// Its name among those of its conductor.
    pub key: String,
    /// When it ended, in Unix milliseconds.
    pub at: i64,
    /// How long it took.
    pub ms: u64,
    /// The title of the child that ran it.
    pub job: Option<String>,
    /// As the program names it.
    pub tool: String,
    /// The command, the file or what else it was given.
    pub what: String,
    /// Where.
    pub folder: String,
    /// The exit code, when it is known.
    pub exit: Option<i32>,
    /// The program was told it failed.
    pub failed: bool,
    /// What came back, nothing hidden or cut yet.
    pub output: String,
    /// Where the program put an output too long to tell.
    pub file: Option<PathBuf>,
}

/// A line of a file. `id` and `at` stay first: they are read without the rest.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    id: String,
    /// When it ended; every line of a file is later than the one before.
    at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    job: Option<String>,
    tool: String,
    what: String,
    folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exit: Option<i32>,
    failed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ms: Option<u64>,
    lines: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cut: Option<u64>,
    output: String,
}

#[derive(Debug, Default)]
struct Queue {
    waiting: VecDeque<(String, Ran)>,
    bytes: usize,
    /// Calls left out, by conductor.
    lost: BTreeMap<String, u64>,
    writing: bool,
}

/// Takes what ended and writes it on a thread of its own, so a slow disk holds no turn.
#[derive(Debug)]
pub(crate) struct Writer {
    folder: PathBuf,
    queue: Arc<Mutex<Queue>>,
    /// When the last line of each file is of.
    last: Arc<Mutex<HashMap<String, i64>>>,
    task: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Writer {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            queue: Arc::default(),
            last: Arc::default(),
            task: Mutex::default(),
        }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Hands over what a conductor ran. Never waits for the disk.
    pub(crate) fn send(&self, owner: &str, ran: Vec<Ran>) {
        if ran.is_empty() {
            return;
        }
        let mut queue = lock(&self.queue);
        for one in ran {
            let size = size_of(&one);
            if queue.bytes + size > MAX_WAITING {
                *queue.lost.entry(owner.to_owned()).or_default() += 1;
                continue;
            }
            queue.bytes += size;
            queue.waiting.push_back((owner.to_owned(), one));
        }
        if std::mem::replace(&mut queue.writing, true) {
            return;
        }
        let (folder, queue, last) = (
            self.folder.clone(),
            Arc::clone(&self.queue),
            Arc::clone(&self.last),
        );
        let task = tokio::task::spawn_blocking(move || {
            std::thread::sleep(GATHER);
            drain(&folder, &queue, &mut lock(&last));
        });
        *lock(&self.task) = Some(task);
    }

    /// Waits a moment for what was handed over before.
    pub(crate) async fn caught_up(&self) {
        for _ in 0..CATCH_UP {
            if !lock(&self.queue).writing {
                return;
            }
            tokio::time::sleep(CATCH_UP_STEP).await;
        }
    }

    /// Done once all that was handed over is written.
    pub(crate) async fn finish(&self) {
        loop {
            let Some(task) = lock(&self.task).take() else {
                return;
            };
            let _ = task.await;
        }
    }
}

fn size_of(ran: &Ran) -> usize {
    ran.output.len() + ran.what.len() + ran.folder.len()
}

/// Writes until nothing waits.
fn drain(folder: &Path, queue: &Mutex<Queue>, last: &mut HashMap<String, i64>) {
    loop {
        let next = lock(queue).waiting.pop_front();
        if let Some((owner, ran)) = next {
            let size = size_of(&ran);
            let written = add(folder, &owner, ran, last);
            let mut queue = lock(queue);
            queue.bytes -= size;
            if !written {
                *queue.lost.entry(owner).or_default() += 1;
            }
            continue;
        }
        let missing = std::mem::take(&mut lock(queue).lost);
        for (owner, count) in missing {
            if !add(folder, &owner, left_out(count), last) {
                // Said with the next one that can be written.
                *lock(queue).lost.entry(owner).or_default() += count;
            }
        }
        let mut queue = lock(queue);
        if queue.waiting.is_empty() {
            queue.writing = false;
            return;
        }
    }
}

/// The line that stands for calls that could not be kept.
fn left_out(count: u64) -> Ran {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    });
    Ran {
        key: format!("{now}-0"),
        at: now,
        tool: "App".to_owned(),
        what: format!("(App) Bỏ {count} lệnh ở đây: ổ đĩa không ghi kịp"),
        failed: true,
        ..Ran::default()
    }
}

/// Whether it worked.
fn add(folder: &Path, owner: &str, ran: Ran, last: &mut HashMap<String, i64>) -> bool {
    let added = append(folder, owner, record_of(ran), last);
    if let Err(error) = &added {
        // The file may end in half a line: looked at again before the next one.
        last.remove(owner);
        eprintln!("[Orchestra] could not write a trace: {error}");
    }
    added.is_ok()
}

fn append(
    folder: &Path,
    owner: &str,
    mut record: Record,
    last: &mut HashMap<String, i64>,
) -> io::Result<()> {
    let [path, old] = files(folder, owner);
    let before = if let Some(before) = last.get(owner) {
        *before
    } else {
        fs::create_dir_all(folder)?;
        mend(&path)?;
        read::last_at(&path)
            .or_else(|| read::last_at(&old))
            .unwrap_or(0)
    };
    // Also when the clock was put back: pages go by it.
    record.at = record.at.max(before + 1);
    let mut line = serde_json::to_vec(&record)?;
    line.push(b'\n');
    let size = fs::metadata(&path).map_or(0, |file| file.len());
    if size > 0 && size + line.len() as u64 > MAX_FILE {
        fs::rename(&path, &old)?;
    }
    open(&path)?.write_all(&line)?;
    last.insert(owner.to_owned(), record.at);
    Ok(())
}

/// The file of a conductor and the full one before it.
fn files(folder: &Path, owner: &str) -> [PathBuf; 2] {
    [
        folder.join(format!("{owner}.ndjson")),
        folder.join(format!("{owner}.1.ndjson")),
    ]
}

/// To add to; only its owner may read it.
fn open(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Ends a line the app was cut off in, so that the next one is whole.
fn mend(path: &Path) -> io::Result<()> {
    let Ok(mut file) = File::open(path) else {
        return Ok(());
    };
    let mut end = *b"\n";
    if file.seek(SeekFrom::End(-1)).is_ok() {
        file.read_exact(&mut end)?;
    }
    if end == *b"\n" {
        return Ok(());
    }
    open(path)?.write_all(b"\n")
}

/// Hides first and cuts then: half a key at a cut would be no key to the filter.
fn record_of(ran: Ran) -> Record {
    let (whole, skipped) = match &ran.file {
        Some(file) => own_file(file).unwrap_or((ran.output, 0)),
        None => (ran.output, 0),
    };
    let output = crate::conductor::filtered(&plain(&whole));
    let lines = output.lines().count() as u64;
    let (output, cut) = cut(&output, MAX_OUTPUT, skipped);
    Record {
        id: ran.key,
        at: ran.at,
        job: ran.job.map(|title| redact(&title)),
        what: self::cut(&hidden_command(&plain(&ran.what)), MAX_WHAT, 0).0,
        tool: plain(&ran.tool),
        folder: ran.folder,
        exit: ran.exit,
        failed: ran.failed,
        ms: Some(ran.ms),
        lines,
        cut,
        output,
    }
}

/// An output the program wrote to a file, and the bytes of its middle that were not even read.
fn own_file(path: &Path) -> Option<(String, u64)> {
    // Looked at before it is opened: a pipe in its place would never open.
    let plain = fs::symlink_metadata(path).is_ok_and(|about| about.is_file());
    if !plain {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let about = file.metadata().ok()?;
    let mut bytes = Vec::new();
    if about.len() <= MAX_OWN_FILE {
        file.take(MAX_OWN_FILE).read_to_end(&mut bytes).ok()?;
        return Some((String::from_utf8_lossy(&bytes).into_owned(), 0));
    }
    let half = MAX_OWN_FILE / 2;
    (&file).take(half).read_to_end(&mut bytes).ok()?;
    file.seek(SeekFrom::End(-i64::try_from(half).ok()?)).ok()?;
    file.take(half).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some((text, about.len() - MAX_OWN_FILE))
}

/// Text without the colours and moves of a terminal; they would also split a key in two.
fn plain(text: &str) -> String {
    static CODES: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)?|[@-Z\\-_])").ok()
    });
    let text = CODES
        .as_ref()
        .map_or_else(|| text.into(), |codes| codes.replace_all(text, ""));
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let seen = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    text.chars().filter(seen).collect()
}

/// As [`crate::conductor::filtered`] hides a setting, but only its value: the rest of the line is
/// the command that was run with it.
fn hidden_command(text: &str) -> String {
    static SETTINGS: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"\b([A-Z][A-Z0-9_]{2,}=)("[^"]*"|'[^']*'|[^\s;&|]+)"#).ok());
    let Some(settings) = SETTINGS.as_ref() else {
        return HIDDEN.to_owned();
    };
    let shown = redact(text);
    let hide = |found: &Captures<'_>| {
        // What the first filter put there has a space in it.
        if HIDDEN.starts_with(&found[2]) {
            found[0].to_owned()
        } else {
            format!("{}{HIDDEN}", &found[1])
        }
    };
    settings.replace_all(&shown, hide).into_owned()
}

/// The start and the end of a text longer than `most`, with what is missing said between them, and
/// how many bytes those are. `skipped` are missing from its middle already.
fn cut(text: &str, most: usize, skipped: u64) -> (String, Option<u64>) {
    if text.len() <= most && skipped == 0 {
        return (text.to_owned(), None);
    }
    let half = (most - MARK) / 2;
    let head = &text[..text.floor_char_boundary(half)];
    // Hiding may have left less than the two ends would take.
    let from = text.len().saturating_sub(half).max(head.len());
    let tail = &text[text.ceil_char_boundary(from)..];
    let left = (text.len() - head.len() - tail.len()) as u64 + skipped;
    let shown = if left < 1024 {
        format!("{left} byte")
    } else {
        format!("{} KB", left / 1024)
    };
    (format!("{head}\n… bỏ {shown} …\n{tail}"), Some(left))
}

#[cfg(test)]
#[path = "trace/tests.rs"]
mod tests;
