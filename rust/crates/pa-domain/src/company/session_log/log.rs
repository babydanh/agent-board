//! The writer: held assistant text, the per-file append state, and the size trim.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use pa_protocol::messages::{CompanySessionLogEntry, CompanySessionLogEntryKind};

use super::entries::{is_log_line, next_sequence, piece_end, utf16_len};
use super::session_log_path;
use crate::company::session_files::js_trim;
use crate::company::state::CompanyError;
use crate::company::store::FileStore;

/// Longest text piece a single text entry carries (UTF-16 units).
const TEXT_PIECE_CHARS: usize = 1500;
/// Wire ceiling for `CompanySessionLogEntry.text` (UTF-16 units).
const ENTRY_TEXT_CHARS: usize = 4000;
/// A log that grows past this is trimmed back to the newest whole lines below.
const TRIM_TRIGGER_BYTES: u64 = 2 * 1024 * 1024;
const TRIM_KEEP_BYTES: u64 = 1024 * 1024;
const PARAGRAPH_BREAK: &str = "\n\n";

/// One entry before the log stamps its `seq` and `at` (`SessionLogInput`).
#[derive(Debug, Clone, PartialEq)]
pub struct SessionLogInput {
    /// What the entry is.
    pub kind: CompanySessionLogEntryKind,
    /// Run epoch it belongs to.
    pub run_epoch: i64,
    /// Task it belongs to.
    pub task_id: Option<String>,
    /// Text; clipped to the wire ceiling when stored.
    pub text: String,
    /// Tool name, for tool entries.
    pub tool_name: Option<String>,
    /// Exit code, for command entries.
    pub exit_code: Option<i64>,
    /// Whether a tool, command or verdict succeeded.
    pub ok: Option<bool>,
}

impl SessionLogInput {
    /// An entry with only the required fields.
    #[must_use]
    pub fn new(kind: CompanySessionLogEntryKind, run_epoch: i64, text: &str) -> Self {
        Self {
            kind,
            run_epoch,
            task_id: None,
            text: text.to_owned(),
            tool_name: None,
            exit_code: None,
            ok: None,
        }
    }
}

/// The run a piece of assistant text belongs to (`SessionLogContext`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLogContext {
    /// Run epoch.
    pub run_epoch: i64,
    /// Task, when the run has one.
    pub task_id: Option<String>,
}

/// Callback for an entry that reached the disk.
pub type EntryHook = Box<dyn FnMut(&str, &CompanySessionLogEntry)>;

/// Callback for a failed write.
pub type WriteErrorHook = Box<dyn FnMut(&str, &io::Error)>;

/// What a [`SessionLog`] needs from its host (`SessionLogOptions`).
pub struct SessionLogOptions {
    /// Directory holding one `<sessionId>.jsonl` per session.
    pub directory: PathBuf,
    /// Timestamp source (ISO text), called when an entry is accepted.
    pub now: Box<dyn FnMut() -> String>,
    /// Receives each entry after it has been appended to disk, in `seq` order.
    pub on_entry: EntryHook,
    /// Receives a failed write (Node logs it with `console.error`); the log goes on with the next
    /// entry and the failed one's `seq` is not consumed.
    pub on_write_error: WriteErrorHook,
}

struct HeldText {
    context: SessionLogContext,
    text: String,
}

/// Append state of one file.
#[derive(Clone, Copy)]
struct FileState {
    next_seq: i64,
    bytes: u64,
    /// True after a failed or torn append, so the next line starts clean.
    needs_newline: bool,
}

/// The durable per-session activity log of one directory (`SessionLog`).
pub struct SessionLog<F: FileStore> {
    fs: F,
    options: SessionLogOptions,
    /// Held text per session, in the order the sessions first held any.
    held: Vec<(String, HeldText)>,
    files: HashMap<PathBuf, FileState>,
}

pub(super) fn read_log_file(fs: &impl FileStore, path: &Path) -> io::Result<String> {
    match fs.read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

impl<F: FileStore> SessionLog<F> {
    /// A log writing into `options.directory` through `fs`.
    pub fn new(fs: F, options: SessionLogOptions) -> Self {
        Self {
            fs,
            options,
            held: Vec::new(),
            files: HashMap::new(),
        }
    }

    /// Accumulate assistant text. Text is emitted through the last paragraph break and, when a run
    /// has no breaks, in pieces of at most 1500 UTF-16 units.
    ///
    /// # Errors
    /// `session_log_invalid` when a piece is emitted for an id that is not a safe file name.
    pub fn text(
        &mut self,
        session_id: &str,
        context: &SessionLogContext,
        chunk: &str,
    ) -> Result<(), CompanyError> {
        if chunk.is_empty() {
            return Ok(());
        }
        if self
            .run_of(session_id)
            .is_some_and(|run| run.context != *context)
        {
            self.flush(session_id)?;
        }
        let ready = self.hold(session_id, context, chunk);
        for piece in ready {
            self.emit_text(session_id, context, &piece)?;
        }
        Ok(())
    }

    fn run_of(&self, session_id: &str) -> Option<&HeldText> {
        self.held
            .iter()
            .find(|(id, _)| id == session_id)
            .map(|(_, run)| run)
    }

    /// Adds `chunk` to the held run and takes out what is complete: the text through the last
    /// paragraph break, then pieces while more than 1500 units remain.
    fn hold(&mut self, session_id: &str, context: &SessionLogContext, chunk: &str) -> Vec<String> {
        let index = self
            .held
            .iter()
            .position(|(id, _)| id == session_id)
            .unwrap_or_else(|| {
                let run = HeldText {
                    context: context.clone(),
                    text: String::new(),
                };
                self.held.push((session_id.to_owned(), run));
                self.held.len() - 1
            });
        let run = &mut self.held[index].1;
        run.text.push_str(chunk);
        let mut ready = Vec::new();
        if let Some(paragraph_end) = run.text.rfind(PARAGRAPH_BREAK) {
            let rest = run.text.split_off(paragraph_end + PARAGRAPH_BREAK.len());
            run.text.truncate(paragraph_end);
            ready.push(std::mem::replace(&mut run.text, rest));
        }
        while utf16_len(&run.text) > TEXT_PIECE_CHARS {
            let end = piece_end(&run.text, TEXT_PIECE_CHARS);
            let rest = run.text.split_off(end);
            ready.push(std::mem::replace(&mut run.text, rest));
        }
        ready
    }

    /// Emit whatever text is held for one session.
    ///
    /// # Errors
    /// `session_log_invalid` for an id that is not a safe file name.
    pub fn flush(&mut self, session_id: &str) -> Result<(), CompanyError> {
        let Some(index) = self.held.iter().position(|(id, _)| id == session_id) else {
            return Ok(());
        };
        let (_, run) = self.held.remove(index);
        self.emit_text(session_id, &run.context, &run.text)
    }

    /// Emit every held text, for quiescence, shutdown and crashes.
    ///
    /// # Errors
    /// `session_log_invalid` for an id that is not a safe file name.
    pub fn flush_all(&mut self) -> Result<(), CompanyError> {
        let ids: Vec<String> = self.held.iter().map(|(id, _)| id.clone()).collect();
        for id in ids {
            self.flush(&id)?;
        }
        Ok(())
    }

    /// Record one non-text entry. Held text goes first so the order is kept.
    ///
    /// # Errors
    /// `session_log_invalid` for an id that is not a safe file name.
    pub fn record(&mut self, session_id: &str, input: SessionLogInput) -> Result<(), CompanyError> {
        self.flush(session_id)?;
        self.enqueue(session_id, input)
    }

    /// Emit held text. Writes are synchronous here, so every entry is on disk when this returns
    /// (Node's `drain` also waits for its write queue).
    ///
    /// # Errors
    /// `session_log_invalid` for an id that is not a safe file name.
    pub fn drain(&mut self) -> Result<(), CompanyError> {
        self.flush_all()
    }

    fn emit_text(
        &mut self,
        session_id: &str,
        context: &SessionLogContext,
        raw: &str,
    ) -> Result<(), CompanyError> {
        let mut rest = raw;
        while !rest.is_empty() {
            let end = piece_end(rest, TEXT_PIECE_CHARS);
            let piece = js_trim(&rest[..end]);
            let piece_text = piece.to_owned();
            rest = &rest[end..];
            if piece_text.is_empty() {
                continue;
            }
            let input = SessionLogInput {
                task_id: context.task_id.clone(),
                ..SessionLogInput::new(
                    CompanySessionLogEntryKind::Text,
                    context.run_epoch,
                    &piece_text,
                )
            };
            self.enqueue(session_id, input)?;
        }
        Ok(())
    }

    fn enqueue(
        &mut self,
        session_id: &str,
        mut input: SessionLogInput,
    ) -> Result<(), CompanyError> {
        let path = session_log_path(&self.options.directory, session_id)?;
        let at = (self.options.now)();
        input
            .text
            .truncate(piece_end(&input.text, ENTRY_TEXT_CHARS));
        if let Err(error) = self.append(session_id, &path, at, input) {
            (self.options.on_write_error)(session_id, &error);
        }
        Ok(())
    }

    /// Load the append state of one file the first time this log touches it.
    fn open_file(&mut self, path: &Path) -> io::Result<FileState> {
        if let Some(known) = self.files.get(path) {
            return Ok(*known);
        }
        self.fs.create_dir_all(&self.options.directory)?;
        let content = read_log_file(&self.fs, path)?;
        let state = FileState {
            next_seq: next_sequence(&content),
            bytes: content.len() as u64,
            needs_newline: !content.is_empty() && !content.ends_with('\n'),
        };
        self.files.insert(path.to_path_buf(), state);
        Ok(state)
    }

    fn append(
        &mut self,
        session_id: &str,
        path: &Path,
        at: String,
        body: SessionLogInput,
    ) -> io::Result<()> {
        let mut state = self.open_file(path)?;
        let entry = CompanySessionLogEntry {
            seq: state.next_seq,
            at,
            kind: body.kind,
            run_epoch: body.run_epoch,
            task_id: body.task_id,
            text: body.text,
            tool_name: body.tool_name,
            exit_code: body.exit_code,
            ok: body.ok,
        };
        let json = serde_json::to_string(&entry).map_err(io::Error::other)?;
        let line = format!("{}{json}\n", if state.needs_newline { "\n" } else { "" });
        if let Err(error) = self.fs.append_synced(path, line.as_bytes()) {
            // The line may be partly on disk. The next append starts a fresh line and readers
            // skip the fragment; the seq is not consumed.
            state.needs_newline = true;
            self.files.insert(path.to_path_buf(), state);
            return Err(error);
        }
        state.next_seq += 1;
        state.bytes += line.len() as u64;
        state.needs_newline = false;
        self.files.insert(path.to_path_buf(), state);
        (self.options.on_entry)(session_id, &entry);
        if state.bytes > TRIM_TRIGGER_BYTES {
            self.trim(path, state)?;
        }
        Ok(())
    }

    /// Keep the newest whole lines up to 1 MiB; the rewrite is atomic.
    fn trim(&mut self, path: &Path, mut state: FileState) -> io::Result<()> {
        let content = read_log_file(&self.fs, path)?;
        let mut kept: Vec<&str> = Vec::new();
        let mut size = 0u64;
        for line in content.split('\n').rev() {
            if !is_log_line(line) {
                continue;
            }
            let cost = line.len() as u64 + 1;
            if size + cost > TRIM_KEEP_BYTES {
                break;
            }
            kept.push(line);
            size += cost;
        }
        kept.reverse();
        let data = if kept.is_empty() {
            String::new()
        } else {
            format!("{}\n", kept.join("\n"))
        };
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        self.fs.write_synced(&temp, data.as_bytes())?;
        self.fs.rename(&temp, path)?;
        state.bytes = data.len() as u64;
        state.needs_newline = false;
        self.files.insert(path.to_path_buf(), state);
        Ok(())
    }
}
