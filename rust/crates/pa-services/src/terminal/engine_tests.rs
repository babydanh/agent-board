use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::engine::{CreateSpec, Engine, Outlet, TAIL_KEPT, keep_tail};

/// What the engine sent out, in order.
#[derive(Debug)]
enum Event {
    Data(Value),
    Exit(u64, Value),
}

struct Collect(std::sync::Mutex<Sender<Event>>);

impl Outlet for Collect {
    fn data(&self, _generation: u64, frame: &Value) {
        let _ = self.0.lock().map(|tx| tx.send(Event::Data(frame.clone())));
    }

    fn exit(&self, generation: u64, frame: &Value) {
        let _ = self
            .0
            .lock()
            .map(|tx| tx.send(Event::Exit(generation, frame.clone())));
    }

    fn log(&self, _generation: u64, _message: &str) {}
}

fn engine() -> (Arc<Engine>, Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    (
        Arc::new(Engine::new(Box::new(Collect(std::sync::Mutex::new(tx))))),
        rx,
    )
}

#[cfg(windows)]
fn shell(script: &str) -> (String, Vec<String>) {
    let cmd = pa_os::system::system_program("cmd.exe");
    (
        cmd.to_string_lossy().into_owned(),
        vec!["/d".to_owned(), "/c".to_owned(), script.to_owned()],
    )
}

#[cfg(unix)]
fn shell(script: &str) -> (String, Vec<String>) {
    (
        "/bin/sh".to_owned(),
        vec!["-c".to_owned(), script.to_owned()],
    )
}

#[cfg(windows)]
const LONG: &str = "echo tc-ready & ping -n 30 127.0.0.1 >NUL";
#[cfg(unix)]
const LONG: &str = "echo tc-ready; sleep 30";

#[cfg(windows)]
const ECHO_EXIT_3: &str = "echo tc-hello & exit 3";
#[cfg(unix)]
const ECHO_EXIT_3: &str = "echo tc-hello; exit 3";

fn spec(id: i64, serial: &str, script: &str) -> CreateSpec {
    let (file, args) = shell(script);
    CreateSpec {
        id,
        serial: serial.to_owned(),
        file,
        args,
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        env: std::env::vars().collect::<BTreeMap<_, _>>(),
        cols: 80,
        rows: 24,
    }
}

/// Events until (and including) the first exit, or until `limit`.
fn until_exit(rx: &Receiver<Event>, limit: Duration) -> Vec<Event> {
    let deadline = Instant::now() + limit;
    let mut events = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(event) = rx.recv_timeout(left) else {
            break;
        };
        let exit = matches!(event, Event::Exit(..));
        events.push(event);
        if exit {
            break;
        }
    }
    events
}

/// Data text received until `needle` shows up (or the limit passes).
fn until_text(rx: &Receiver<Event>, needle: &str, limit: Duration) -> (String, u64) {
    let deadline = Instant::now() + limit;
    let (mut text, mut offset) = (String::new(), 0);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(Event::Data(frame)) = rx.recv_timeout(left) else {
            break;
        };
        text.push_str(frame["data"].as_str().unwrap_or_default());
        offset = frame["offset"].as_u64().unwrap_or_default();
        if text.contains(needle) {
            break;
        }
    }
    (text, offset)
}

fn start(engine: &Engine, generation: u64, spec: &CreateSpec) -> u32 {
    let ticket = engine.reserve(generation, spec).expect("reserve");
    engine.spawn(&ticket, spec).expect("spawn")
}

#[test]
fn create_should_stream_the_output_and_end_with_the_exit_code() {
    let (engine, rx) = engine();
    let pid = start(&engine, 1, &spec(5, "s1", ECHO_EXIT_3));
    assert!(pid > 0);
    let events = until_exit(&rx, Duration::from_secs(15));
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            Event::Data(frame) => frame["data"].as_str().map(str::to_owned),
            Event::Exit(..) => None,
        })
        .collect();
    assert!(text.contains("tc-hello"), "{text:?}");
    let Some(Event::Exit(1, exit)) = events.last() else {
        panic!("no exit: {events:?}");
    };
    assert_eq!(
        (
            exit["id"].as_i64(),
            exit["serial"].as_str(),
            exit["exitCode"].as_u64()
        ),
        (Some(5), Some("s1"), Some(3))
    );
}

#[test]
fn data_offsets_should_count_the_bytes_of_every_chunk_so_far() {
    let (engine, rx) = engine();
    start(&engine, 1, &spec(6, "s1", ECHO_EXIT_3));
    let mut total = 0u64;
    for event in until_exit(&rx, Duration::from_secs(15)) {
        if let Event::Data(frame) = event {
            total += frame["data"].as_str().map_or(0, |data| data.len() as u64);
            assert_eq!(frame["offset"].as_u64(), Some(total));
        }
    }
    assert!(total > 0);
}

#[test]
fn snapshot_should_carry_the_offset_of_the_output_it_covers() {
    let (engine, rx) = engine();
    start(&engine, 1, &spec(7, "s1", LONG));
    let (_, seen) = until_text(&rx, "tc-ready", Duration::from_secs(15));
    // Let the console settle so no chunk is in flight.
    std::thread::sleep(Duration::from_millis(500));
    let mut seen = seen;
    while let Ok(Event::Data(frame)) = rx.try_recv() {
        seen = frame["offset"].as_u64().unwrap_or(seen);
    }
    let snapshot = engine.snapshot(1, "s1");
    engine.close_generation(1);
    assert_eq!(snapshot["offset"].as_u64(), Some(seen), "{snapshot}");
    assert!(
        snapshot["data"]
            .as_str()
            .is_some_and(|data| data.contains("tc-ready")),
        "{snapshot}"
    );
}

#[test]
fn reserve_should_refuse_a_generation_that_has_closed() {
    let (engine, _rx) = engine();
    engine.close_generation(4);
    assert!(engine.reserve(4, &spec(1, "s1", LONG)).is_err());
}

#[test]
fn close_generation_should_kill_the_terminals_of_that_generation() {
    let (engine, rx) = engine();
    start(&engine, 2, &spec(1, "s1", LONG));
    until_text(&rx, "tc-ready", Duration::from_secs(15));
    engine.close_generation(2);
    let events = until_exit(&rx, Duration::from_secs(10));
    assert!(
        matches!(events.last(), Some(Event::Exit(2, _))),
        "{events:?}"
    );
}

#[test]
fn close_generation_should_leave_other_generations_running() {
    let (engine, rx) = engine();
    start(&engine, 2, &spec(1, "s1", LONG));
    start(&engine, 3, &spec(1, "s1", LONG));
    engine.close_generation(2);
    until_exit(&rx, Duration::from_secs(10));
    let live = engine.list(3)["live"].as_array().map_or(0, Vec::len);
    engine.close_generation(3);
    assert_eq!(live, 1);
}

#[test]
fn a_dispose_that_lands_before_the_reserve_should_refuse_that_terminal() {
    let (engine, _rx) = engine();
    let spec = spec(9, "s1", LONG);
    assert!(engine.dispose_mark(1, 9, "s1").kill.is_none());
    assert_eq!(
        engine.reserve(1, &spec).err().as_deref(),
        Some(super::engine::DISPOSED)
    );
}

#[test]
fn a_dispose_that_lands_before_the_spawn_should_kill_the_new_terminal() {
    let (engine, rx) = engine();
    let spec = spec(9, "s1", LONG);
    let ticket = engine.reserve(1, &spec).expect("reserve");
    assert!(engine.dispose_mark(1, 9, "s1").kill.is_none());
    engine.spawn(&ticket, &spec).expect("spawn");
    let events = until_exit(&rx, Duration::from_secs(10));
    assert!(
        matches!(events.last(), Some(Event::Exit(1, _))),
        "{events:?}"
    );
}

#[test]
fn overflow_should_end_the_terminal_with_terminal_input_overflow() {
    let (engine, rx) = engine();
    start(&engine, 1, &spec(3, "s1", LONG));
    engine.overflow(1, 3);
    let events = until_exit(&rx, Duration::from_secs(10));
    let Some(Event::Exit(1, exit)) = events.last() else {
        panic!("no exit: {events:?}");
    };
    assert_eq!(exit["error"].as_str(), Some("terminal_input_overflow"));
}

#[test]
fn list_should_name_live_terminals_and_the_exit_codes_of_ended_ones() {
    let (engine, rx) = engine();
    start(&engine, 1, &spec(1, "a", ECHO_EXIT_3));
    until_exit(&rx, Duration::from_secs(15));
    start(&engine, 1, &spec(2, "b", LONG));
    let list = engine.list(1);
    engine.close_generation(1);
    assert_eq!(list["live"][0]["serial"].as_str(), Some("b"), "{list}");
    assert_eq!(list["exited"][0]["exitCode"].as_u64(), Some(3), "{list}");
}

#[test]
fn write_should_reach_the_process_in_the_terminal() {
    let (engine, rx) = engine();
    #[cfg(windows)]
    let (file, args) = (
        pa_os::system::system_program("cmd.exe")
            .to_string_lossy()
            .into_owned(),
        vec!["/d".to_owned(), "/q".to_owned()],
    );
    #[cfg(unix)]
    let (file, args) = ("/bin/sh".to_owned(), Vec::new());
    let spec = CreateSpec {
        file,
        args,
        ..spec(4, "s1", "")
    };
    start(&engine, 1, &spec);
    // The expansion is in the output only, so the echo of the typed line cannot match.
    #[cfg(windows)]
    let (typed, needle) = ("echo tc-typed-%COMSPEC:~0,0%x\r", "tc-typed-x");
    #[cfg(unix)]
    let (typed, needle) = ("echo tc-typed-$((1))x\r", "tc-typed-1x");
    engine.write(1, "s1", typed);
    let (text, _) = until_text(&rx, needle, Duration::from_secs(15));
    engine.close_generation(1);
    assert!(text.contains(needle), "{text:?}");
}

#[test]
fn snapshot_of_an_ended_terminal_should_answer_its_exit() {
    let (engine, rx) = engine();
    start(&engine, 1, &spec(8, "s1", ECHO_EXIT_3));
    until_exit(&rx, Duration::from_secs(15));
    let snapshot = engine.snapshot(1, "s1");
    assert_eq!(
        snapshot["exited"]["exitCode"].as_u64(),
        Some(3),
        "{snapshot}"
    );
}

#[test]
fn a_spawn_that_fails_should_leave_an_exit_for_the_resync() {
    let (engine, _rx) = engine();
    let missing = std::env::temp_dir().join("pa-no-such-program-engine");
    let spec = CreateSpec {
        file: missing.to_string_lossy().into_owned(),
        args: Vec::new(),
        ..spec(11, "s1", "")
    };
    let ticket = engine.reserve(1, &spec).expect("reserve");
    assert!(engine.spawn(&ticket, &spec).is_err());
    let list = engine.list(1);
    assert_eq!(
        (
            list["exited"][0]["serial"].as_str(),
            list["exited"][0]["exitCode"].as_u64()
        ),
        (Some("s1"), Some(1)),
        "{list}"
    );
}

/// The offset of the last data frame before the exit.
fn final_offset(rx: &Receiver<Event>) -> u64 {
    let mut offset = 0;
    for event in until_exit(rx, Duration::from_secs(15)) {
        if let Event::Data(frame) = event {
            offset = frame["offset"].as_u64().unwrap_or(offset);
        }
    }
    offset
}

#[test]
fn snapshot_of_an_ended_terminal_should_keep_its_last_output_and_offset() {
    let (engine, rx) = engine();
    start(&engine, 1, &spec(12, "s1", ECHO_EXIT_3));
    let offset = final_offset(&rx);
    let snapshot = engine.snapshot(1, "s1");
    assert_eq!(snapshot["offset"].as_u64(), Some(offset), "{snapshot}");
    assert!(
        snapshot["tail"]
            .as_str()
            .is_some_and(|tail| tail.contains("tc-hello") && tail.len() as u64 == offset),
        "{snapshot}"
    );
}

#[test]
fn list_should_carry_the_final_offset_of_an_ended_terminal() {
    let (engine, rx) = engine();
    start(&engine, 1, &spec(13, "s1", ECHO_EXIT_3));
    let offset = final_offset(&rx);
    let list = engine.list(1);
    assert_eq!(list["exited"][0]["offset"].as_u64(), Some(offset), "{list}");
}

#[test]
fn keep_tail_should_keep_at_most_the_last_bytes_on_a_char_boundary() {
    let mut tail = String::new();
    for _ in 0..(TAIL_KEPT / 2 + 7) {
        keep_tail(&mut tail, "é");
    }
    keep_tail(&mut tail, "z");
    assert!(
        tail.len() <= TAIL_KEPT && tail.len() >= TAIL_KEPT - 1 && tail.ends_with("éz"),
        "{}",
        tail.len()
    );
}
