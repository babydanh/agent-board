#![expect(
    clippy::disallowed_methods,
    reason = "tests set up and inspect real log files through std::fs"
)]

use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use pa_protocol::messages::{CompanySessionLogEntry, CompanySessionLogEntryKind as Kind};

use super::*;
use crate::company::store::std_fs::StdFs;
use crate::company::store::tests::TempHome;

const NOW: &str = "2026-01-01T00:00:00.000Z";
const CONTEXT: SessionLogContext = SessionLogContext {
    run_epoch: 1,
    task_id: None,
};

type Received = Rc<RefCell<Vec<CompanySessionLogEntry>>>;

fn context(run_epoch: i64) -> SessionLogContext {
    SessionLogContext {
        run_epoch,
        task_id: None,
    }
}

fn state(text: &str) -> SessionLogInput {
    SessionLogInput::new(Kind::State, 1, text)
}

fn tool(name: &str, text: &str) -> SessionLogInput {
    SessionLogInput {
        tool_name: Some(name.to_owned()),
        ..SessionLogInput::new(Kind::Tool, 1, text)
    }
}

fn setup() -> (TempHome, PathBuf) {
    let home = TempHome::new("session-log");
    let directory = home.0.join("logs");
    (home, directory)
}

fn log_file(directory: &Path, session_id: &str) -> PathBuf {
    directory.join(format!("{session_id}.jsonl"))
}

fn new_log<F: FileStore>(fs: F, directory: &Path, received: &Received) -> SessionLog<F> {
    let sink = Rc::clone(received);
    SessionLog::new(
        fs,
        SessionLogOptions {
            directory: directory.to_path_buf(),
            now: Box::new(|| NOW.to_owned()),
            on_entry: Box::new(move |_, entry| sink.borrow_mut().push(entry.clone())),
            on_write_error: Box::new(|_, _| {}),
        },
    )
}

fn received() -> Received {
    Rc::new(RefCell::new(Vec::new()))
}

fn read(directory: &Path, session_id: &str, limit: usize) -> Vec<CompanySessionLogEntry> {
    read_session_log(&StdFs, directory, session_id, limit).unwrap()
}

fn texts(entries: &[CompanySessionLogEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.text.as_str()).collect()
}

// Node: "appends one timestamped JSON line per entry with a contiguous seq"
#[test]
fn appends_one_timestamped_json_line_per_entry_with_a_contiguous_seq() {
    let (_home, directory) = setup();
    let seen = received();
    let mut log = new_log(StdFs, &directory, &seen);
    log.record("s1", state("Phiên đã khởi động.")).unwrap();
    log.record("s1", tool("read", "read")).unwrap();
    log.record(
        "s1",
        SessionLogInput {
            task_id: Some("T1".to_owned()),
            ok: Some(true),
            ..SessionLogInput::new(Kind::Verdict, 1, "QA chấp thuận.")
        },
    )
    .unwrap();
    log.drain().unwrap();

    let content = std::fs::read_to_string(log_file(&directory, "s1")).unwrap();
    assert_eq!(content.lines().count(), 3);
    assert!(content.ends_with('\n'));

    let entries = read(&directory, "s1", 10);
    assert_eq!(entries.iter().map(|e| e.seq).collect::<Vec<_>>(), [0, 1, 2]);
    let kinds: Vec<Kind> = entries.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [Kind::State, Kind::Tool, Kind::Verdict]);
    assert!(entries.iter().all(|e| e.at == NOW && e.run_epoch == 1));
    assert_eq!(entries[2].task_id.as_deref(), Some("T1"));
    assert_eq!(entries[2].ok, Some(true));
    assert_eq!(entries[2].text, "QA chấp thuận.");
    assert_eq!(
        seen.borrow().iter().map(|e| e.seq).collect::<Vec<_>>(),
        [0, 1, 2]
    );
}

// Node: "continues the seq and keeps history when a new instance reopens the log"
#[test]
fn continues_the_seq_and_keeps_history_when_a_new_instance_reopens_the_log() {
    let (_home, directory) = setup();
    let mut first = new_log(StdFs, &directory, &received());
    first.record("s1", state("a")).unwrap();
    first.record("s1", state("b")).unwrap();
    first.drain().unwrap();

    let mut second = new_log(StdFs, &directory, &received());
    second
        .record("s1", SessionLogInput::new(Kind::State, 2, "c"))
        .unwrap();
    second.drain().unwrap();

    let entries = read(&directory, "s1", 10);
    let pairs: Vec<(i64, &str)> = entries.iter().map(|e| (e.seq, e.text.as_str())).collect();
    assert_eq!(pairs, [(0, "a"), (1, "b"), (2, "c")]);
}

// Node: "replays only the newest limit entries, oldest first"
#[test]
fn replays_only_the_newest_limit_entries_oldest_first() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    for index in 0..5 {
        log.record("s1", state(&format!("e{index}"))).unwrap();
    }
    log.drain().unwrap();
    assert_eq!(texts(&read(&directory, "s1", 2)), ["e3", "e4"]);
    assert_eq!(read(&directory, "s1", SESSION_LOG_MAX_LIMIT).len(), 5);
    assert_eq!(read(&directory, "s1", 0).len(), 0);
}

// Node: "replays an unknown session as an empty log"
#[test]
fn replays_an_unknown_session_as_an_empty_log() {
    let (_home, directory) = setup();
    assert_eq!(
        read(&directory, "never-ran", SESSION_LOG_DEFAULT_LIMIT).len(),
        0
    );
}

// Node: "accepts only session ids that are safe as file names"
#[test]
fn accepts_only_session_ids_that_are_safe_as_file_names() {
    assert!(is_session_log_id("abc-DEF_123"));
    assert!(is_session_log_id(&"a".repeat(128)));
    assert!(!is_session_log_id(&"a".repeat(129)));
    assert!(!is_session_log_id("../escape"));
    assert!(!is_session_log_id(""));
    assert!(!is_session_log_id("with space"));
    assert!(!is_session_log_id("dot.dot"));
    assert!(!is_session_log_id("tiếng"));
    assert_eq!(
        session_log_directory(Path::new("/ns")),
        Path::new("/ns").join("logs")
    );
    let (_home, directory) = setup();
    let Err(SessionLogError::Company(error)) =
        read_session_log(&StdFs, &directory, "../escape", 10)
    else {
        panic!("an unsafe id must be refused")
    };
    assert_eq!(error.code, "session_log_invalid");
    assert_eq!(error.message, "Not a session id: ../escape");
    let mut log = new_log(StdFs, &directory, &received());
    assert_eq!(
        log.record("../escape", state("x")).unwrap_err().code,
        "session_log_invalid"
    );
}

// Node: "coalesces text at paragraph breaks and holds the rest until flushed"
#[test]
fn coalesces_text_at_paragraph_breaks_and_holds_the_rest_until_flushed() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    log.text("s1", &CONTEXT, "Xin chào.\n\nĐây là ").unwrap();
    log.text("s1", &CONTEXT, "đoạn hai.").unwrap();
    // The first paragraph is complete; the second stays held.
    assert_eq!(texts(&read(&directory, "s1", 10)), ["Xin chào."]);

    log.flush("s1").unwrap();
    log.drain().unwrap();
    let entries = read(&directory, "s1", 10);
    assert!(entries.iter().all(|e| e.kind == Kind::Text));
    assert_eq!(texts(&entries), ["Xin chào.", "Đây là đoạn hai."]);
}

// Node: "keeps the epochs of text apart and flushes the first run before the second"
#[test]
fn keeps_the_epochs_of_text_apart_and_flushes_the_first_run_before_the_second() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    log.text("s1", &context(1), "alpha").unwrap();
    log.text("s1", &context(2), "beta").unwrap();
    log.drain().unwrap();
    let entries = read(&directory, "s1", 10);
    let pairs: Vec<(i64, &str)> = entries
        .iter()
        .map(|e| (e.run_epoch, e.text.as_str()))
        .collect();
    assert_eq!(pairs, [(1, "alpha"), (2, "beta")]);
}

#[test]
fn a_different_task_also_splits_the_held_text_and_the_task_id_is_kept() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    let task = |id: &str| SessionLogContext {
        run_epoch: 1,
        task_id: Some(id.to_owned()),
    };
    log.text("s1", &task("T1"), "one").unwrap();
    log.text("s1", &task("T2"), "two").unwrap();
    log.text("s1", &task("T2"), " more").unwrap();
    log.drain().unwrap();
    let entries = read(&directory, "s1", 10);
    let pairs: Vec<(Option<&str>, &str)> = entries
        .iter()
        .map(|e| (e.task_id.as_deref(), e.text.as_str()))
        .collect();
    assert_eq!(pairs, [(Some("T1"), "one"), (Some("T2"), "two more")]);
}

// Node: "keeps held text ahead of a later non-text entry"
#[test]
fn keeps_held_text_ahead_of_a_later_non_text_entry() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    log.text("s1", &CONTEXT, "thinking aloud").unwrap();
    log.record("s1", state("Phiên đã đậu.")).unwrap();
    log.drain().unwrap();
    let entries = read(&directory, "s1", 10);
    assert_eq!(
        entries.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Kind::Text, Kind::State]
    );
    assert_eq!(entries.iter().map(|e| e.seq).collect::<Vec<_>>(), [0, 1]);
}

// Node: "splits an unbroken run into pieces of at most 1500 code units without splitting a surrogate pair"
#[test]
fn splits_an_unbroken_run_into_pieces_of_at_most_1500_code_units_keeping_pairs_whole() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    let run = format!("{}😀{}", "a".repeat(1499), "b".repeat(100));
    log.text("s1", &CONTEXT, &run).unwrap();
    log.flush("s1").unwrap();
    log.drain().unwrap();
    let entries = read(&directory, "s1", 10);
    let expected_second = format!("😀{}", "b".repeat(100));
    assert_eq!(texts(&entries), ["a".repeat(1499), expected_second]);
    assert!(
        entries
            .iter()
            .all(|e| e.text.encode_utf16().count() <= 1500)
    );
}

#[test]
fn whitespace_only_pieces_are_dropped_and_pieces_are_trimmed() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    log.text("s1", &CONTEXT, "  padded  \n\n \n\n").unwrap();
    log.flush("s1").unwrap();
    assert_eq!(texts(&read(&directory, "s1", 10)), ["padded"]);
    // A chunk that is empty is ignored altogether.
    log.text("s1", &CONTEXT, "").unwrap();
    log.flush("s1").unwrap();
    assert_eq!(read(&directory, "s1", 10).len(), 1);
}

// Node: "clips a stored entry to 4000 characters"
#[test]
fn clips_a_stored_entry_to_4000_characters() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    log.record(
        "s1",
        SessionLogInput::new(Kind::Error, 1, &"x".repeat(5000)),
    )
    .unwrap();
    log.drain().unwrap();
    assert_eq!(read(&directory, "s1", 10)[0].text.len(), 4000);
    // A pair that would straddle the cut is dropped whole.
    let straddling = format!("{}😀", "y".repeat(3999));
    log.record("s1", SessionLogInput::new(Kind::Error, 1, &straddling))
        .unwrap();
    assert_eq!(read(&directory, "s1", 10)[1].text, "y".repeat(3999));
}

// Node: "pushes each entry only after it is on disk, in seq order"
#[test]
fn pushes_each_entry_only_after_it_is_on_disk_in_seq_order() {
    let (_home, directory) = setup();
    let on_disk = Rc::new(RefCell::new(Vec::new()));
    let seen = received();
    let (disk_sink, entry_sink, dir) = (Rc::clone(&on_disk), Rc::clone(&seen), directory.clone());
    let mut log = SessionLog::new(
        StdFs,
        SessionLogOptions {
            directory: directory.clone(),
            now: Box::new(|| NOW.to_owned()),
            on_entry: Box::new(move |session_id, entry| {
                let content = std::fs::read_to_string(log_file(&dir, session_id)).unwrap();
                disk_sink
                    .borrow_mut()
                    .push(content.contains(&format!("\"seq\":{},", entry.seq)));
                entry_sink.borrow_mut().push(entry.clone());
            }),
            on_write_error: Box::new(|_, _| {}),
        },
    );
    log.record("s1", state("first")).unwrap();
    log.record("s1", state("second")).unwrap();
    log.drain().unwrap();
    assert_eq!(*on_disk.borrow(), [true, true]);
    assert_eq!(
        seen.borrow().iter().map(|e| e.seq).collect::<Vec<_>>(),
        [0, 1]
    );
}

/// A [`FileStore`] whose first append fails, as a full disk would.
struct FailsFirstAppend {
    inner: StdFs,
    failed: Cell<bool>,
}

impl FileStore for FailsFirstAppend {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }
    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        self.inner.read_range(path, offset, len)
    }
    fn len(&self, path: &Path) -> io::Result<u64> {
        self.inner.len(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }
    fn exists_no_follow(&self, path: &Path) -> bool {
        self.inner.exists_no_follow(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.inner.create_dir_all(path)
    }
    fn write_new_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        self.inner.write_new_synced(path, data)
    }
    fn write_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        self.inner.write_synced(path, data)
    }
    fn append_synced(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        if self.failed.replace(true) {
            self.inner.append_synced(path, data)
        } else {
            Err(io::Error::other("disk full"))
        }
    }
    fn truncate_synced(&self, path: &Path, len: u64) -> io::Result<()> {
        self.inner.truncate_synced(path, len)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        self.inner.list_dir(path)
    }
    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        self.inner.modified(path)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_file(path)
    }
}

// Node: "does not consume a sequence number when an append fails"
#[test]
fn does_not_consume_a_sequence_number_when_an_append_fails() {
    let (_home, directory) = setup();
    let seen = received();
    let errors = Rc::new(RefCell::new(Vec::new()));
    let (entry_sink, error_sink) = (Rc::clone(&seen), Rc::clone(&errors));
    let mut log = SessionLog::new(
        FailsFirstAppend {
            inner: StdFs,
            failed: Cell::new(false),
        },
        SessionLogOptions {
            directory: directory.clone(),
            now: Box::new(|| NOW.to_owned()),
            on_entry: Box::new(move |_, entry| entry_sink.borrow_mut().push(entry.clone())),
            on_write_error: Box::new(move |session_id, error| {
                error_sink
                    .borrow_mut()
                    .push(format!("{session_id}: {error}"));
            }),
        },
    );
    log.record("s1", state("lost")).unwrap();
    log.record("s1", state("kept")).unwrap();
    log.drain().unwrap();

    let entries = read(&directory, "s1", 10);
    let pairs: Vec<(i64, &str)> = entries.iter().map(|e| (e.seq, e.text.as_str())).collect();
    assert_eq!(pairs, [(0, "kept")]);
    assert_eq!(texts(&seen.borrow()), ["kept"]);
    assert_eq!(*errors.borrow(), ["s1: disk full"]);
}

// Node: "starts a fresh line after a torn tail and skips the fragment on replay"
#[test]
fn starts_a_fresh_line_after_a_torn_tail_and_skips_the_fragment_on_replay() {
    let (_home, directory) = setup();
    std::fs::create_dir_all(&directory).unwrap();
    let valid: Vec<String> = (0..2)
        .map(|seq| {
            format!("{{\"seq\":{seq},\"at\":\"{NOW}\",\"kind\":\"state\",\"runEpoch\":1,\"text\":\"e{seq}\"}}")
        })
        .collect();
    std::fs::write(
        log_file(&directory, "s1"),
        format!("{}\n{{\"seq\":2,\"at\":\"{NOW}\"", valid.join("\n")),
    )
    .unwrap();

    let mut log = new_log(StdFs, &directory, &received());
    log.record("s1", state("after tear")).unwrap();
    log.drain().unwrap();

    let entries = read(&directory, "s1", 10);
    let pairs: Vec<(i64, &str)> = entries.iter().map(|e| (e.seq, e.text.as_str())).collect();
    assert_eq!(pairs, [(0, "e0"), (1, "e1"), (2, "after tear")]);
}

#[test]
fn a_line_of_an_unknown_kind_is_skipped_on_replay_but_its_seq_is_not_reused() {
    let (_home, directory) = setup();
    std::fs::create_dir_all(&directory).unwrap();
    let known = format!(
        "{{\"seq\":0,\"at\":\"{NOW}\",\"kind\":\"state\",\"runEpoch\":1,\"text\":\"old\"}}"
    );
    let alien = format!(
        "{{\"seq\":7,\"at\":\"{NOW}\",\"kind\":\"hologram\",\"runEpoch\":1,\"text\":\"x\"}}"
    );
    let not_an_entry = "{\"seq\":9}";
    std::fs::write(
        log_file(&directory, "s1"),
        format!("{known}\n{alien}\n{not_an_entry}\n[1,2]\n\n"),
    )
    .unwrap();
    let mut log = new_log(StdFs, &directory, &received());
    log.record("s1", state("new")).unwrap();
    let entries = read(&directory, "s1", 10);
    let pairs: Vec<(i64, &str)> = entries.iter().map(|e| (e.seq, e.text.as_str())).collect();
    assert_eq!(pairs, [(0, "old"), (8, "new")]);
}

// Node: "trims to the newest whole lines once the log passes 2 MiB"
#[test]
fn trims_to_the_newest_whole_lines_once_the_log_passes_2_mib() {
    let (_home, directory) = setup();
    std::fs::create_dir_all(&directory).unwrap();
    let text = "x".repeat(1100);
    let lines: Vec<String> = (0..2000)
        .map(|seq| {
            format!("{{\"seq\":{seq},\"at\":\"{NOW}\",\"kind\":\"text\",\"runEpoch\":1,\"text\":\"{text}\"}}")
        })
        .collect();
    std::fs::write(
        log_file(&directory, "big"),
        format!("{}\n", lines.join("\n")),
    )
    .unwrap();

    let mut log = new_log(StdFs, &directory, &received());
    log.record("big", state("latest")).unwrap();
    log.drain().unwrap();

    let size = std::fs::metadata(log_file(&directory, "big"))
        .unwrap()
        .len();
    assert!(size <= 1024 * 1024, "{size}");
    assert!(size > 900 * 1024, "{size}");
    let leftovers = log_file(&directory, "big").with_extension("jsonl.tmp");
    assert!(!leftovers.exists());

    let entries = read(&directory, "big", 500);
    let last = entries.last().unwrap();
    assert_eq!((last.seq, last.text.as_str()), (2000, "latest"));
    let seqs: Vec<i64> = entries.iter().map(|e| e.seq).collect();
    let first = seqs[0];
    assert!(first > 0);
    let expected: Vec<i64> = (first..first + i64::try_from(seqs.len()).unwrap()).collect();
    assert_eq!(seqs, expected);
}

// Node: "tallies each tool call once from its start entry, and each skill read by its name"
#[test]
fn tallies_each_tool_call_once_from_its_start_entry_and_each_skill_read_by_its_name() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    log.record("s1", tool("read", "skill://brand")).unwrap();
    log.record("s1", tool("read", "skill://brand")).unwrap();
    log.record("s1", tool("read", "src/app.ts")).unwrap();
    log.record("s1", tool("read", "skill://")).unwrap();
    log.record("s1", tool("bash", "ls")).unwrap();
    // The end of a failed call repeats the call; it must not count twice.
    log.record(
        "s1",
        SessionLogInput {
            ok: Some(false),
            ..tool("bash", "ls")
        },
    )
    .unwrap();
    // An entry with no tool name, or of another kind, is not a call.
    log.record("s1", SessionLogInput::new(Kind::Tool, 1, "anonymous"))
        .unwrap();
    log.record("s1", state("skill://ignored")).unwrap();
    log.drain().unwrap();

    let tally = tally_session_tools(&StdFs, &directory, "s1").unwrap();
    assert_eq!(
        tally.tools,
        [("read".to_owned(), 4), ("bash".to_owned(), 1)]
    );
    assert_eq!(tally.skills, [("brand".to_owned(), 2)]);
}

// Node: "tallies an unknown session as no calls"
#[test]
fn tallies_an_unknown_session_as_no_calls() {
    let (_home, directory) = setup();
    let tally = tally_session_tools(&StdFs, &directory, "never-ran").unwrap();
    assert!(tally.tools.is_empty() && tally.skills.is_empty());
}

#[test]
fn removing_a_log_erases_it_and_removing_an_absent_one_is_fine() {
    let (_home, directory) = setup();
    let mut log = new_log(StdFs, &directory, &received());
    log.record("s1", state("x")).unwrap();
    assert!(log_file(&directory, "s1").exists());
    remove_session_log(&StdFs, &directory, "s1").unwrap();
    assert!(!log_file(&directory, "s1").exists());
    remove_session_log(&StdFs, &directory, "s1").unwrap();
    assert!(matches!(
        remove_session_log(&StdFs, &directory, "../x"),
        Err(SessionLogError::Company(_))
    ));
}
