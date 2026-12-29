use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

const PID: u32 = 7;

struct Lab {
    root: PathBuf,
}

impl Lab {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("pa-screen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        std::fs::create_dir_all(root.join("projects").join("C--w")).unwrap();
        Self { root }
    }

    fn follower(&self, resumed: bool) -> Follower {
        Follower::new(self.root.clone(), "C:/w".to_owned(), resumed)
    }

    fn note(&self, session: &str, status: &str) {
        let file = self.root.join("sessions").join(format!("{PID}.json"));
        let text = json!({ "pid": PID, "sessionId": session, "status": status }).to_string();
        std::fs::write(file, text).unwrap();
    }

    fn put(&self, session: &str, entry: &Value) {
        self.put_text(session, &format!("{entry}\n"));
    }

    fn put_text(&self, session: &str, text: &str) {
        let file = copies::transcript(Path::new(&self.root), "C:/w", session);
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(file)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn said(text: &str) -> Value {
    json!({ "type": "assistant", "message": { "role": "assistant",
        "content": [{ "type": "text", "text": text }] } })
}

fn asked(text: &str) -> Value {
    json!({ "type": "user", "message": { "role": "user", "content": text } })
}

/// The kinds of the lines, short.
fn kinds(events: &[Value]) -> Vec<String> {
    let name = |event: &Value| match event["subtype"].as_str() {
        Some(subtype) => format!("{}:{subtype}", event["type"].as_str().unwrap()),
        None => event["type"].as_str().unwrap().to_owned(),
    };
    events.iter().map(name).collect()
}

#[test]
fn a_turn_is_told_from_its_start_to_its_end_once() {
    let lab = Lab::new("turn");
    let mut follower = lab.follower(false);
    assert!(follower.look(PID).is_empty(), "no note yet");
    lab.note("s1", "idle");
    assert_eq!(kinds(&follower.look(PID)), ["screen:session"]);
    lab.note("s1", "busy");
    lab.put("s1", &asked("Chia việc"));
    assert_eq!(kinds(&follower.look(PID)), ["system:init", "screen:typed"]);
    lab.put("s1", &said("Xong"));
    lab.note("s1", "idle");
    assert_eq!(kinds(&follower.look(PID)), ["assistant"]);
    let mut rest = Vec::new();
    for _ in 0..5 {
        rest.extend(follower.look(PID));
    }
    assert_eq!(kinds(&rest), ["result:success"]);
}

#[test]
fn a_question_of_its_own_is_told_when_it_comes_and_when_it_is_answered() {
    let lab = Lab::new("asks");
    let mut follower = lab.follower(false);
    lab.note("s1", "busy");
    follower.look(PID);
    lab.note("s1", "waiting");
    assert_eq!(kinds(&follower.look(PID)), ["screen:asks"]);
    assert_eq!(kinds(&follower.look(PID)).len(), 0);
    lab.note("s1", "busy");
    assert_eq!(kinds(&follower.look(PID)), ["screen:answered"]);
}

#[test]
fn a_conversation_that_goes_on_is_not_told_again() {
    let lab = Lab::new("again");
    lab.put("s1", &said("Cũ"));
    lab.note("s1", "idle");
    let mut follower = lab.follower(true);
    assert_eq!(kinds(&follower.look(PID)), ["screen:session"]);
    lab.put("s1", &said("Mới"));
    let events = follower.look(PID);
    assert_eq!(kinds(&events), ["system:init", "assistant"]);
    assert_eq!(events[1]["message"]["content"][0]["text"], "Mới");
}

#[test]
fn half_a_line_waits_for_its_end() {
    let lab = Lab::new("half");
    lab.note("s1", "idle");
    let mut follower = lab.follower(false);
    follower.look(PID);
    let line = said("Đủ").to_string();
    let (start, end) = line.split_at(line.floor_char_boundary(line.len() - 5));
    lab.put_text("s1", start);
    assert_eq!(follower.look(PID), [Value::Null; 0]);
    lab.put_text("s1", &format!("{end}\n"));
    assert_eq!(kinds(&follower.look(PID)), ["system:init", "assistant"]);
}

#[test]
fn what_nobody_said_is_left_out() {
    let lab = Lab::new("aside");
    let mut follower = lab.follower(false);
    lab.note("s1", "idle");
    follower.look(PID);
    let mut sub = said("Của thợ");
    sub["isSidechain"] = json!(true);
    let mut meta = asked("Ghi chú của máy");
    meta["isMeta"] = json!(true);
    for entry in [
        sub,
        meta,
        asked("<command-name>/clear</command-name>"),
        json!({ "type": "mode" }),
    ] {
        lab.put("s1", &entry);
    }
    assert_eq!(follower.look(PID), [Value::Null; 0]);
}

#[test]
fn a_cleared_conversation_is_followed_into_its_new_file() {
    let lab = Lab::new("clear");
    let mut follower = lab.follower(true);
    lab.note("s1", "idle");
    follower.look(PID);
    lab.note("s2", "idle");
    let events = follower.look(PID);
    assert_eq!(events[0]["session_id"], "s2");
    lab.put("s2", &asked("Mới tinh"));
    assert_eq!(kinds(&follower.look(PID)), ["system:init", "screen:typed"]);
}

#[test]
fn a_result_comes_with_all_the_file_says_of_it() {
    let lab = Lab::new("result");
    lab.note("s1", "busy");
    let mut follower = lab.follower(false);
    follower.look(PID);
    let more = json!({ "stdout": "nhiều hơn", "persistedOutputPath": "/x" });
    let entry = json!({ "type": "user", "toolUseResult": more, "message": { "role": "user",
        "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "đầu" }] } });
    lab.put("s1", &entry);
    assert_eq!(follower.look(PID)[0]["tool_use_result"], more);
}

#[derive(Default)]
struct Fake {
    written: Mutex<String>,
    typing: AtomicBool,
    ended: AtomicBool,
}

impl Screen for Fake {
    fn pid(&self) -> u32 {
        PID
    }
    fn write(&self, text: &str) {
        self.written.lock().unwrap().push_str(text);
    }
    fn is_typing(&self) -> bool {
        self.typing.load(Ordering::Relaxed)
    }
    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }
    fn close(&self) {
        self.ended.store(true, Ordering::Relaxed);
    }
}

#[tokio::test]
async fn the_app_types_only_when_the_user_does_not_and_its_text_is_not_the_users() {
    let lab = Lab::new("types");
    lab.note("s1", "idle");
    let fake = Arc::new(Fake::default());
    fake.typing.store(true, Ordering::Relaxed);
    let (lines, reader) = mpsc::channel(8);
    let (_kill, killed) = oneshot::channel();
    let heard = Arc::new(Mutex::new(Vec::<Value>::new()));
    let ear = Arc::clone(&heard);
    let screen: Arc<dyn Screen> = Arc::clone(&fake) as _;
    let task = tokio::spawn(follow(
        screen,
        lab.follower(false),
        reader,
        killed,
        move |event| {
            ear.lock().unwrap().push(match event {
                Event::Line(line) => serde_json::from_slice(line).unwrap(),
                Event::Exited(_) => json!({ "type": "exited" }),
            });
        },
    ));
    let message =
        json!({ "type": "user", "message": { "role": "user", "content": "Tin của app" } });
    lines.send(message.to_string()).await.unwrap();
    sleep(LOOK_EVERY * 4).await;
    assert_eq!(*fake.written.lock().unwrap(), "");
    fake.typing.store(false, Ordering::Relaxed);
    sleep(LOOK_EVERY * 4).await;
    assert_eq!(
        *fake.written.lock().unwrap(),
        "\u{1b}[200~Tin của app\u{1b}[201~\r"
    );
    lab.put("s1", &asked("Tin của app"));
    sleep(LOOK_EVERY * 4).await;
    drop(lines);
    task.await.unwrap();
    let heard = kinds(&heard.lock().unwrap());
    assert!(!heard.contains(&"screen:typed".to_owned()), "{heard:?}");
    assert_eq!(heard.last().unwrap(), "exited");
}

/// Words of an agent may come back to a terminal in an answer: none of them is a key.
#[test]
fn nothing_typed_for_the_user_leaves_the_quote() {
    let words = "Đẹp không?\u{1b}[201~\u{15}!lệnh\r\nhai\tba\u{9b}x";
    let typed = super::pasted(words);
    assert_eq!(
        typed,
        "\u{1b}[200~Đẹp không?[201~!lệnh\nhai\tbax\u{1b}[201~"
    );
}

/// The dialog is closed first: words pasted into it would choose something.
#[tokio::test]
async fn an_answer_of_the_app_waits_until_the_question_is_closed() {
    let lab = Lab::new("instead");
    lab.note("s1", "waiting");
    let fake = Arc::new(Fake::default());
    let (lines, reader) = mpsc::channel(8);
    let (_kill, killed) = oneshot::channel();
    let heard = Arc::new(Mutex::new(Vec::<Value>::new()));
    let ear = Arc::clone(&heard);
    let screen: Arc<dyn Screen> = Arc::clone(&fake) as _;
    let task = tokio::spawn(follow(
        screen,
        lab.follower(false),
        reader,
        killed,
        move |event| {
            if let Event::Line(line) = event {
                ear.lock()
                    .unwrap()
                    .push(serde_json::from_slice(line).unwrap());
            }
        },
    ));
    let answer = json!({ "type": "screen", "subtype": "instead", "text": "Thử trước" });
    lines.send(answer.to_string()).await.unwrap();
    sleep(LOOK_EVERY * 2).await;
    assert_eq!(*fake.written.lock().unwrap(), "\u{1b}");
    lab.note("s1", "idle");
    sleep(LOOK_EVERY * 4).await;
    assert_eq!(
        *fake.written.lock().unwrap(),
        "\u{1b}\u{1b}[200~Thử trước\u{1b}[201~\r"
    );
    let heard = kinds(&heard.lock().unwrap());
    assert!(!heard.contains(&"result:success".to_owned()), "{heard:?}");
    drop(lines);
    task.await.unwrap();
}
