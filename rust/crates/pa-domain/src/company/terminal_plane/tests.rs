use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::*;
use crate::company::engine::IdSource;

const SESSION: &str = "session-1";
const EPOCH: i64 = 2;
const START: TerminalSize = TerminalSize {
    cols: 120,
    rows: 32,
};

/// Ids in order: `id-1`, `id-2`, …
#[derive(Default)]
struct Ids(usize);

impl IdSource for Ids {
    fn next_id(&mut self) -> String {
        self.0 += 1;
        format!("id-{}", self.0)
    }
}

/// A PTY host that records every call; a spawned PTY starts at 80x24 like the Node suite's shell.
#[derive(Default, Clone)]
struct FakePty {
    log: Rc<RefCell<Vec<String>>>,
}

impl FakePty {
    fn calls(&self) -> Vec<String> {
        self.log.borrow().clone()
    }
    fn push(&self, call: String) {
        self.log.borrow_mut().push(call);
    }
}

impl TerminalPty for FakePty {
    fn write(&mut self, pty_id: &str, data: &str) -> Result<(), CompanyError> {
        self.push(format!("write {pty_id} {data}"));
        Ok(())
    }
    fn resize(&mut self, pty_id: &str, cols: u16, rows: u16) -> Result<(), CompanyError> {
        self.push(format!("resize {pty_id} {cols}x{rows}"));
        Ok(())
    }
    fn kill(&mut self, pty_id: &str) -> Result<(), CompanyError> {
        self.push(format!("kill {pty_id}"));
        Ok(())
    }
}

impl TerminalSpawner for FakePty {
    fn spawn(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        pty_id: &str,
    ) -> Result<TerminalSize, CompanyError> {
        self.push(format!("spawn {session_id} {run_epoch} {pty_id}"));
        Ok(TerminalSize { cols: 80, rows: 24 })
    }
}

/// A mirror whose screen is exactly the bytes it was fed, as the Node tests' helper snapshot.
struct RawMirror(Vec<u8>);

impl TerminalMirror for RawMirror {
    fn new(_cols: u16, _rows: u16) -> Self {
        Self(Vec::new())
    }
    fn feed(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
    fn resize(&mut self, _cols: u16, _rows: u16) {}
    fn snapshot(&mut self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }
}

/// A mirror whose snapshot is its size, to see the plane resize it.
struct SizedMirror(u16, u16);

impl TerminalMirror for SizedMirror {
    fn new(cols: u16, rows: u16) -> Self {
        Self(cols, rows)
    }
    fn feed(&mut self, _bytes: &[u8]) {}
    fn resize(&mut self, cols: u16, rows: u16) {
        self.0 = cols;
        self.1 = rows;
    }
    fn snapshot(&mut self) -> String {
        format!("{}x{}", self.0, self.1)
    }
}

fn gateway<M: TerminalMirror>() -> (RunnerTerminalGateway<FakePty, M>, FakePty) {
    let pty = FakePty::default();
    let mut gateway = RunnerTerminalGateway::new(pty.clone());
    gateway.open_run(SESSION, EPOCH, START);
    (gateway, pty)
}

fn decode(base64: &str) -> String {
    String::from_utf8(STANDARD.decode(base64).unwrap()).unwrap()
}

fn replay(handle: &TerminalHandle) -> &pa_protocol::messages::TerminalSnapshotMessage {
    handle.replay.as_ref().unwrap()
}

fn key() -> String {
    runner_pty_session_id(SESSION, EPOCH)
}

// Node: "replays the framebuffer on attach, newer than every frame sent before it"
#[test]
fn attach_replays_the_framebuffer_newer_than_every_frame_before_it() {
    let screen = "\x1b[31mred\x1b[0m line\r\nsecond line\r\n";
    let (mut terminal, _) = gateway::<RawMirror>();
    assert_eq!(
        terminal
            .output(SESSION, EPOCH, screen.as_bytes())
            .unwrap()
            .seq,
        1
    );
    assert_eq!(terminal.next_seq(SESSION, EPOCH), Some(2));

    let handle = terminal
        .attach(SESSION, EPOCH, None, None, &mut Ids::default())
        .unwrap();

    assert_eq!(replay(&handle).seq, 3);
    assert_eq!(decode(&replay(&handle).data), screen);
    assert_eq!(terminal.next_seq(SESSION, EPOCH), Some(4));
}

// Node: "keeps counting across a detach, so a reattached viewer accepts the new replay"
#[test]
fn seq_keeps_counting_across_a_detach() {
    let (mut terminal, pty) = gateway::<RawMirror>();
    let mut ids = Ids::default();
    terminal.output(SESSION, EPOCH, b"screen\r\n");
    let first = terminal
        .attach(SESSION, EPOCH, None, None, &mut ids)
        .unwrap();
    let last_seen = terminal.next_seq(SESSION, EPOCH).unwrap();
    terminal.detach(SESSION, EPOCH, &first.lease_id).unwrap();
    terminal.next_seq(SESSION, EPOCH); // output while nobody watches

    let second = terminal
        .attach(SESSION, EPOCH, None, None, &mut ids)
        .unwrap();

    assert!(replay(&second).seq > last_seen);
    // Detaching closed a window, it did not stop the run.
    assert!(terminal.is_live(SESSION, EPOCH));
    assert!(pty.calls().is_empty(), "{:?}", pty.calls());
}

// Node: "replays only the newest lines of a large framebuffer, from a line start"
#[test]
fn a_large_framebuffer_replays_only_its_newest_lines_from_a_line_start() {
    let lines: Vec<String> = (0..4000)
        .map(|i| format!("\x1b[32mline {i}\x1b[0m {}", "x".repeat(20)))
        .collect();
    let (mut terminal, _) = gateway::<RawMirror>();
    terminal.output(SESSION, EPOCH, lines.join("\r\n").as_bytes());

    let handle = terminal
        .attach(SESSION, EPOCH, None, None, &mut Ids::default())
        .unwrap();
    let replayed = decode(&replay(&handle).data);

    assert!(replayed.len() <= MAX_SNAPSHOT_BYTES);
    assert!(replayed.starts_with("\x1b[32mline "), "{}", &replayed[..40]);
    assert!(replayed.ends_with(lines.last().unwrap().as_str()));
}

// Node: "TC-SHARE-36 gives the screen as text without taking the viewer lease or sending anything"
#[test]
fn peek_gives_the_screen_as_text_without_a_lease_or_input() {
    let (mut terminal, pty) = gateway::<RawMirror>();
    terminal.output(SESSION, EPOCH, b"hello\r\nworld");

    let peek = terminal.peek(SESSION).unwrap();

    assert_eq!(
        peek,
        PeekScreen {
            cols: 120,
            rows: 32,
            text: "hello\r\nworld".to_owned()
        }
    );
    assert!(!terminal.has_viewer(SESSION, EPOCH));
    assert_eq!(pty.calls(), Vec::<String>::new());
}

// Node: "TC-SHARE-37 is absent when the session has no live run"
#[test]
fn peek_is_absent_without_a_live_run() {
    let mut terminal: RunnerTerminalGateway<FakePty, RawMirror> =
        RunnerTerminalGateway::new(FakePty::default());
    assert_eq!(terminal.peek(SESSION), None);
    terminal.open_run(SESSION, EPOCH, START);
    terminal.forget_run(SESSION, EPOCH);
    assert_eq!(terminal.peek(SESSION), None);
}

// Node: "TC-SHARE-38 relays only the output of this run, decoded, and stops after unsubscribe"
// (in part: unsubscribing is the host's plumbing).
#[test]
fn output_is_keyed_by_run_and_decodes_whole() {
    let (mut terminal, _) = gateway::<RawMirror>();
    let frame = terminal.output(SESSION, EPOCH, "héllo".as_bytes()).unwrap();
    assert_eq!(
        (frame.session_id.as_str(), frame.run_epoch),
        (SESSION, EPOCH)
    );
    assert_eq!(terminal.output("other", 1, b"nope"), None);
    assert_eq!(terminal.output(SESSION, EPOCH - 1, b"nope"), None);

    let mut decoder = Utf8ChunkDecoder::new();
    assert_eq!(
        decoder.write(&STANDARD.decode(&frame.data).unwrap()),
        "héllo"
    );
    assert_eq!(terminal.peek(SESSION).unwrap().text, "héllo");
}

// Node: "TC-SHARE-39 keeps a multi-byte character split across two chunks whole"
#[test]
fn a_character_split_across_two_chunks_stays_whole() {
    let bytes = "€".as_bytes();
    let mut decoder = Utf8ChunkDecoder::new();
    let mut seen = decoder.write(&bytes[..1]);
    assert_eq!(seen, "");
    seen.push_str(&decoder.write(&bytes[1..]));
    assert_eq!(seen, "€");
    // A broken byte is one replacement mark, and decoding goes on after it.
    assert_eq!(decoder.write(b"a\xffb"), "a\u{FFFD}b");
}

// Node: "TC-SHARE-40 reports the exit of this run" (the closed frame; the listener is plumbing).
#[test]
fn the_exit_of_this_run_is_a_closed_frame() {
    let (mut terminal, _) = gateway::<RawMirror>();
    terminal.next_seq(SESSION, EPOCH);

    let closed = terminal.closed(SESSION, EPOCH, Some(7)).unwrap();

    assert_eq!(closed.seq, 2);
    assert_eq!(closed.reason, "the native process exited with code 7");
    assert_eq!(terminal.closed("other", 1, Some(7)), None);
    let unknown = terminal.closed(SESSION, EPOCH, None).unwrap();
    assert_eq!(
        unknown.reason,
        "the native process exited with code undefined"
    );
}

#[test]
fn a_restart_retires_the_old_epoch_and_its_lease() {
    let (mut terminal, pty) = gateway::<RawMirror>();
    let mut ids = Ids::default();
    let old = terminal
        .attach(SESSION, EPOCH, None, None, &mut ids)
        .unwrap();

    terminal.open_run(SESSION, EPOCH + 1, START);

    let err = terminal
        .write(SESSION, EPOCH, "ls\r", &old.lease_id)
        .unwrap_err();
    assert_eq!(err.code, "terminal_session_not_live");
    let err = terminal
        .attach(SESSION, EPOCH, None, None, &mut ids)
        .unwrap_err();
    assert_eq!(err.code, "terminal_session_not_live");
    let err = terminal
        .write(SESSION, EPOCH + 1, "ls\r", &old.lease_id)
        .unwrap_err();
    assert_eq!(err.code, "invalid_terminal_lease");
    assert_eq!(terminal.next_seq(SESSION, EPOCH + 1), Some(1));
    assert_eq!(pty.calls(), Vec::<String>::new());
}

#[test]
fn a_superseded_lease_can_neither_type_resize_nor_detach() {
    let (mut terminal, pty) = gateway::<RawMirror>();
    let mut ids = Ids::default();
    let controller = terminal
        .attach(SESSION, EPOCH, None, None, &mut ids)
        .unwrap();
    let replacement = terminal
        .attach(SESSION, EPOCH, None, None, &mut ids)
        .unwrap();
    assert_ne!(controller.lease_id, replacement.lease_id);

    let lease = &controller.lease_id;
    let errors = [
        terminal.write(SESSION, EPOCH, "x", lease).unwrap_err().code,
        terminal
            .resize(SESSION, EPOCH, 100, 30, lease)
            .unwrap_err()
            .code,
        terminal.detach(SESSION, EPOCH, lease).unwrap_err().code,
    ];
    assert_eq!(errors, ["invalid_terminal_lease"; 3]);
    assert!(terminal.has_viewer(SESSION, EPOCH));

    terminal
        .write(SESSION, EPOCH, "ok\r", &replacement.lease_id)
        .unwrap();
    terminal
        .detach(SESSION, EPOCH, &replacement.lease_id)
        .unwrap();
    assert!(!terminal.has_viewer(SESSION, EPOCH));
    let err = terminal
        .detach(SESSION, EPOCH, &replacement.lease_id)
        .unwrap_err();
    assert_eq!(err.code, "terminal_not_attached");
    assert_eq!(pty.calls(), [format!("write {} ok\r", key())]);
}

#[test]
fn input_over_the_chunk_bound_is_refused() {
    let (mut terminal, pty) = gateway::<RawMirror>();
    let lease = terminal
        .attach(SESSION, EPOCH, None, None, &mut Ids::default())
        .unwrap()
        .lease_id;

    let err = terminal
        .write(
            SESSION,
            EPOCH,
            &"é".repeat(TERMINAL_INPUT_MAX_BYTES / 2 + 1),
            &lease,
        )
        .unwrap_err();
    assert_eq!(err.code, "terminal_input_too_large");
    terminal
        .write(
            SESSION,
            EPOCH,
            &"a".repeat(TERMINAL_INPUT_MAX_BYTES),
            &lease,
        )
        .unwrap();
    assert_eq!(pty.calls().len(), 1);
}

#[test]
fn an_attach_resizes_the_pty_and_mirror_only_when_the_size_changes() {
    let (mut terminal, pty) = gateway::<SizedMirror>();
    let mut ids = Ids::default();

    let sized = terminal
        .attach(SESSION, EPOCH, Some(100), Some(30), &mut ids)
        .unwrap();
    assert_eq!((sized.cols, sized.rows), (100, 30));
    assert_eq!(decode(&replay(&sized).data), "100x30");
    let same = terminal
        .attach(SESSION, EPOCH, Some(100), Some(30), &mut ids)
        .unwrap();
    let unsized_ = terminal
        .attach(SESSION, EPOCH, None, None, &mut ids)
        .unwrap();
    assert_eq!((unsized_.cols, unsized_.rows), (100, 30));
    assert_eq!(pty.calls(), [format!("resize {} 100x30", key())]);

    terminal
        .resize(SESSION, EPOCH, 90, 20, &unsized_.lease_id)
        .unwrap();
    let peek = terminal.peek(SESSION).unwrap();
    assert_eq!(
        (peek.cols, peek.rows, peek.text.as_str()),
        (90, 20, "90x20")
    );
    assert_ne!(same.lease_id, unsized_.lease_id);
}

#[test]
fn forgetting_a_run_drops_its_viewer_and_counter_but_not_a_newer_run() {
    let (mut terminal, pty) = gateway::<RawMirror>();
    terminal
        .attach(SESSION, EPOCH, None, None, &mut Ids::default())
        .unwrap();

    terminal.forget_run(SESSION, EPOCH);

    assert!(!terminal.has_viewer(SESSION, EPOCH));
    assert_eq!(terminal.next_seq(SESSION, EPOCH), None);
    terminal.open_run(SESSION, EPOCH + 1, START);
    terminal.forget_run(SESSION, EPOCH);
    assert_eq!(terminal.live_epoch(SESSION), Some(EPOCH + 1));
    assert!(
        pty.calls().is_empty(),
        "forgetting never signals the process"
    );
}

fn sessions() -> (TerminalSessions<FakePty, RawMirror>, FakePty, Ids) {
    let pty = FakePty::default();
    (TerminalSessions::new(pty.clone()), pty, Ids::default())
}

// Node: "rejects writes against a stale run epoch"
#[test]
fn sessions_reject_writes_against_a_stale_run_epoch() {
    let (mut sessions, _, mut ids) = sessions();
    let handle = sessions.attach("s", 1, None, None, &mut ids).unwrap();
    assert_ne!(handle.lease_id, "");
    assert_eq!(handle.replay, None);

    sessions
        .write("s", 1, "echo ok\r", &handle.lease_id)
        .unwrap();
    let err = sessions
        .write("s", 0, "echo stale\r", &handle.lease_id)
        .unwrap_err();
    assert_eq!(err.code, "stale_terminal_epoch");
    assert_eq!(err.message, "Session s is at epoch 1, not 0.");
    let err = sessions.write("t", 0, "x", &handle.lease_id).unwrap_err();
    assert_eq!(err.message, "No terminal attached for session t.");
}

// Node: "refuses terminal input when its control lease was superseded"
#[test]
fn sessions_refuse_input_from_a_superseded_lease() {
    let (mut sessions, _, mut ids) = sessions();
    let controller = sessions.attach("s", 4, None, None, &mut ids).unwrap();
    sessions.attach("s", 4, None, None, &mut ids).unwrap();

    let err = sessions
        .write("s", 4, "echo unauthorized\r", &controller.lease_id)
        .unwrap_err();
    assert_eq!(err.code, "invalid_terminal_lease");
}

// Node: "rejects resize when the controller lease has been superseded"
#[test]
fn sessions_reject_resize_from_a_superseded_lease() {
    let (mut sessions, pty, mut ids) = sessions();
    let controller = sessions.attach("s", 5, None, None, &mut ids).unwrap();
    let replacement = sessions.attach("s", 5, None, None, &mut ids).unwrap();

    let err = sessions
        .resize("s", 5, 100, 30, &controller.lease_id)
        .unwrap_err();
    assert_eq!(err.code, "invalid_terminal_lease");
    sessions
        .resize("s", 5, 100, 30, &replacement.lease_id)
        .unwrap();
    assert_eq!(pty.calls().last().unwrap(), "resize id-1 100x30");
    let again = sessions.attach("s", 5, None, None, &mut ids).unwrap();
    assert_eq!((again.cols, again.rows), (100, 30));
}

// Node: "rejects detach when the controller lease has been superseded"
#[test]
fn sessions_reject_detach_from_a_superseded_lease() {
    let (mut sessions, pty, mut ids) = sessions();
    let controller = sessions.attach("s", 6, None, None, &mut ids).unwrap();
    let replacement = sessions.attach("s", 6, None, None, &mut ids).unwrap();

    let err = sessions.detach("s", 6, &controller.lease_id).unwrap_err();
    assert_eq!(err.code, "invalid_terminal_lease");
    assert_eq!(sessions.live_count(), 1);
    sessions.detach("s", 6, &replacement.lease_id).unwrap();
    assert_eq!(sessions.live_count(), 0);
    assert_eq!(pty.calls().last().unwrap(), "kill id-1");
}

// Node: "keeps one PTY per session when a second viewer attaches"
#[test]
fn sessions_keep_one_pty_per_session_run() {
    let (mut sessions, pty, mut ids) = sessions();
    let first = sessions.attach("s", 3, Some(100), None, &mut ids).unwrap();
    let second = sessions.attach("s", 3, None, None, &mut ids).unwrap();

    let spawns = pty
        .calls()
        .iter()
        .filter(|call| call.starts_with("spawn"))
        .count();
    assert_eq!(spawns, 1);
    assert_ne!(second.lease_id, first.lease_id);
    assert_eq!((first.cols, first.rows), (100, 24));
    assert_eq!((second.cols, second.rows), (100, 24));
    assert_eq!(sessions.live_count(), 1);

    sessions.dispose().unwrap();
    assert_eq!(sessions.live_count(), 0);
    assert_eq!(pty.calls(), ["spawn s 3 id-1", "kill id-1"]);
}

// Node: "streams sequenced output and releases the session when the PTY dies"
#[test]
fn sessions_stream_sequenced_output_and_release_on_exit() {
    let (mut sessions, _, mut ids) = sessions();
    let handle = sessions.attach("s", 0, None, None, &mut ids).unwrap();
    sessions
        .write("s", 0, "echo closing-now\r", &handle.lease_id)
        .unwrap();

    let frames: Vec<_> = ["echo closing-now\r\n", "closing-now\r\n"]
        .iter()
        .map(|chunk| sessions.output("id-1", chunk.as_bytes()).unwrap())
        .collect();
    assert_eq!(frames.iter().map(|f| f.seq).collect::<Vec<_>>(), [1, 2]);
    assert!(
        frames
            .iter()
            .all(|f| f.session_id == "s" && f.run_epoch == 0)
    );
    assert!(decode(&sessions.snapshot("s", 0).unwrap()).contains("closing-now"));
    assert_eq!(sessions.output("unknown", b"x"), None);

    let closed = sessions.exited("id-1", Some(0)).unwrap();
    assert_eq!(
        (closed.seq, closed.reason.as_str()),
        (3, "process exited with code 0")
    );
    assert_eq!(sessions.live_count(), 0);
    assert_eq!(sessions.output("id-1", b"late"), None);
}

#[test]
fn a_failed_spawn_leaves_no_binding() {
    struct NoRoom;
    impl TerminalPty for NoRoom {
        fn write(&mut self, _: &str, _: &str) -> Result<(), CompanyError> {
            Ok(())
        }
        fn resize(&mut self, _: &str, _: u16, _: u16) -> Result<(), CompanyError> {
            Ok(())
        }
        fn kill(&mut self, _: &str) -> Result<(), CompanyError> {
            Ok(())
        }
    }
    impl TerminalSpawner for NoRoom {
        fn spawn(&mut self, _: &str, _: i64, _: &str) -> Result<TerminalSize, CompanyError> {
            Err(CompanyError::new("pty_capacity_reached", "full"))
        }
    }
    let mut sessions: TerminalSessions<NoRoom, RawMirror> = TerminalSessions::new(NoRoom);
    let err = sessions
        .attach("s", 1, None, None, &mut Ids::default())
        .unwrap_err();
    assert_eq!(err.code, "pty_capacity_reached");
    assert_eq!(sessions.live_count(), 0);
}

#[test]
fn a_small_framebuffer_is_replayed_whole_and_a_large_one_without_newline_keeps_its_tail() {
    assert_eq!(bound_framebuffer(b"a\nb"), b"a\nb");
    let long = vec![b'x'; MAX_SNAPSHOT_BYTES + 10];
    assert_eq!(bound_framebuffer(&long).len(), MAX_SNAPSHOT_BYTES);
}
