use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use pa_orchestra::service::{Config as ServiceConfig, Service};
use serde_json::json;
use tokio::sync::Notify;

use super::super::Config;
use super::super::feature::{Context, MAX_DATA_BYTES, Spec, Task, data};
use super::*;

/// What the fake feature did, seen from outside. One per test, handed over by `build`.
#[derive(Default)]
struct Notes {
    built: AtomicUsize,
    ended: AtomicUsize,
    feeds: AtomicUsize,
    busy: AtomicBool,
    said: Mutex<Vec<Value>>,
    go: Notify,
}

struct Fake(Arc<Notes>);

/// Counts the feeds that are alive.
struct Feeding(Arc<Notes>);

impl Drop for Feeding {
    fn drop(&mut self) {
        self.0.feeds.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Feature for Fake {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "fake.say" | "desktop.saveImage" | "terminal.input" => {
                    self.0.said.lock().unwrap().push(request.params.clone());
                    Ok(request.params)
                }
                "fake.wait" | "desktop.pickFolder" | "terminal.start" => {
                    self.0.go.notified().await;
                    self.0.said.lock().unwrap().push(json!("waited"));
                    Ok(Value::Null)
                }
                "fake.count" => data(request.upload.unwrap_or_default().len()),
                "fake.much" => data("x".repeat(MAX_DATA_BYTES)),
                "fake.panic" => panic!("a feature with a bug"),
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }

    fn open(self: Arc<Self>, request: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move {
            self.0.feeds.fetch_add(1, Ordering::SeqCst);
            let _feeding = Feeding(Arc::clone(&self.0));
            push.send(json!({ "first": true })).await?;
            assert!(request.name != "fake.panic", "a feed with a bug");
            if request.name == "fake.short" {
                return Err("Hết rồi".to_owned());
            }
            std::future::pending().await
        })
    }

    fn busy(&self) -> bool {
        self.0.busy.load(Ordering::SeqCst)
    }

    fn shutdown(self: Arc<Self>) -> Task<()> {
        Box::pin(async move {
            self.0.ended.fetch_add(1, Ordering::SeqCst);
        })
    }
}

/// The notes of the running test: `build` is a plain function and takes them from here.
static NOTES: Mutex<Vec<(PathBuf, Arc<Notes>)>> = Mutex::new(Vec::new());

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    let all = NOTES.lock().unwrap();
    let notes = all.iter().find(|(home, _)| *home == context.config.home);
    let notes = Arc::clone(&notes.unwrap().1);
    notes.built.fetch_add(1, Ordering::SeqCst);
    Arc::new(Fake(notes))
}

struct Lab {
    home: PathBuf,
    notes: Arc<Notes>,
    registry: Arc<Registry>,
    service: Arc<Service>,
    stop: watch::Sender<bool>,
}

impl Lab {
    async fn new() -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let home = std::env::temp_dir().join(format!("pa-orchestra-client-{id}"));
        let service = ServiceConfig {
            file: home.join("orchestra.json"),
            claude: "no-such-program".into(),
            extra_args: Vec::new(),
            idle: Duration::from_mins(1),
            omp: None,
            sessions: None,
        };
        let service = Service::start(service).await.unwrap();
        let notes = Arc::<Notes>::default();
        NOTES
            .lock()
            .unwrap()
            .push((home.clone(), Arc::clone(&notes)));
        let context = Context {
            config: Config::new(home.clone(), home.clone()),
            service: Arc::clone(&service),
        };
        let fake = Spec {
            name: "fake",
            build: Some(build),
        };
        let desktop = Spec {
            name: "desktop",
            build: Some(build),
        };
        let terminal = Spec {
            name: "terminal",
            build: Some(build),
        };
        let later = Spec {
            name: "later",
            build: None,
        };
        Self {
            home,
            notes,
            registry: Arc::new(Registry::new(vec![fake, desktop, terminal, later], context)),
            service,
            stop: watch::channel(false).0,
        }
    }

    fn client(&self) -> Client {
        Client::new(Arc::clone(&self.registry), self.stop.subscribe())
    }

    async fn end(self) {
        self.registry.shutdown().await;
        self.service.shutdown().await;
        std::fs::remove_dir_all(self.home).unwrap();
    }
}

fn frame(kind: &str, params: &Value) -> Value {
    json!({ "commandId": "k", "type": kind, "params": params })
}

fn say(client: &mut Client, id: &str, frame: &Value) -> Option<Value> {
    let mut frame = frame.clone();
    frame["commandId"] = json!(id);
    assert!(Client::takes(&frame));
    let answer = client.handle(id.to_owned(), frame);
    answer.map(|answer| serde_json::to_value(answer).unwrap())
}

async fn next(client: &mut Client) -> Value {
    let next = tokio::time::timeout(Duration::from_secs(10), client.next());
    serde_json::to_value(next.await.expect("a message")).unwrap()
}

/// Lets the other tasks go on until `done`.
async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("never: {what}");
}

fn count(number: &AtomicUsize) -> usize {
    number.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_feature_is_built_once_on_its_first_use() {
    let lab = Lab::new().await;
    let (mut one, mut two) = (lab.client(), lab.client());
    assert_eq!(count(&lab.notes.built), 0);
    let hello = frame("fake.say", &json!({ "a": 1 }));
    assert_eq!(say(&mut one, "1", &hello), None);
    assert_eq!(
        next(&mut one).await,
        json!({ "type": "reply", "commandId": "1", "data": { "a": 1 } })
    );
    say(&mut two, "2", &hello);
    next(&mut two).await;
    assert_eq!(count(&lab.notes.built), 1);
    lab.end().await;
}

#[tokio::test]
async fn what_is_not_built_or_not_known_is_refused() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    let none = json!({});
    let refused =
        |client: &mut Client, frame: &Value| say(client, "k", frame).unwrap()["message"].clone();
    assert_eq!(refused(&mut client, &frame("later.x", &none)), "Chưa có");
    let open = json!({ "type": "open", "topic": "later", "params": {} });
    assert_eq!(refused(&mut client, &open), "Chưa có");
    assert_eq!(
        refused(&mut client, &frame("nobody.x", &none)),
        UNKNOWN_COMMAND
    );
    assert_eq!(
        refused(&mut client, &json!({ "type": "fake.say" })),
        UNKNOWN_COMMAND
    );
    say(&mut client, "k", &frame("fake.other", &none));
    assert_eq!(next(&mut client).await["message"], UNKNOWN_COMMAND);
    lab.end().await;
}

#[tokio::test]
async fn requests_of_one_client_run_in_order_and_do_not_hold_up_another() {
    let lab = Lab::new().await;
    let (mut one, mut two) = (lab.client(), lab.client());
    say(&mut one, "1", &frame("fake.wait", &json!({})));
    say(&mut one, "2", &frame("fake.say", &json!("after")));
    say(&mut two, "3", &frame("fake.say", &json!("other")));
    next(&mut two).await;
    lab.notes.go.notify_one();
    assert_eq!(
        next(&mut one).await,
        json!({ "type": "ack", "commandId": "1" })
    );
    assert_eq!(next(&mut one).await["commandId"], "2");
    let said = lab.notes.said.lock().unwrap().clone();
    assert_eq!(said, [json!("other"), json!("waited"), json!("after")]);
    lab.end().await;
}

#[tokio::test]
async fn an_open_folder_dialog_does_not_hold_up_the_rest_of_the_desktop() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    say(&mut client, "1", &frame("desktop.pickFolder", &json!({})));
    say(
        &mut client,
        "2",
        &frame("desktop.saveImage", &json!("image")),
    );
    assert_eq!(next(&mut client).await["commandId"], "2");
    lab.notes.go.notify_one();
    assert_eq!(next(&mut client).await["commandId"], "1");
    lab.end().await;
}

#[tokio::test]
async fn a_shell_that_waits_for_its_machine_does_not_hold_up_typing_in_another() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    say(&mut client, "1", &frame("terminal.start", &json!({})));
    say(&mut client, "2", &frame("terminal.input", &json!("ls")));
    assert_eq!(next(&mut client).await["commandId"], "2");
    lab.notes.go.notify_one();
    assert_eq!(next(&mut client).await["commandId"], "1");
    lab.end().await;
}

#[tokio::test]
async fn a_topic_is_fed_only_while_it_is_open() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    let open = json!({ "type": "open", "topic": "fake", "params": {} });
    assert_eq!(
        say(&mut client, "t", &open),
        Some(json!({ "type": "ack", "commandId": "t" }))
    );
    assert_eq!(
        next(&mut client).await,
        json!({ "type": "push", "open": "t", "data": { "first": true } })
    );
    assert_eq!(count(&lab.notes.feeds), 1);
    let close = json!({ "type": "close", "open": "t" });
    assert_eq!(say(&mut client, "c", &close).unwrap()["type"], "ack");
    until("the feed stops", || count(&lab.notes.feeds) == 0).await;
    assert_eq!(say(&mut client, "c2", &close).unwrap()["type"], "ack");
    say(&mut client, "t2", &open);
    next(&mut client).await;
    client.leave();
    until("the feed stops with its client", || {
        count(&lab.notes.feeds) == 0
    })
    .await;
    lab.end().await;
}

#[tokio::test]
async fn a_topic_that_ends_by_itself_says_why() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    say(
        &mut client,
        "t",
        &json!({ "type": "open", "topic": "fake.short", "params": {} }),
    );
    next(&mut client).await;
    assert_eq!(
        next(&mut client).await,
        json!({ "type": "closed", "open": "t", "message": "Hết rồi" })
    );
    lab.end().await;
}

#[tokio::test]
async fn the_last_client_shuts_a_feature_down_unless_it_is_busy() {
    let lab = Lab::new().await;
    let hello = frame("fake.say", &json!({}));
    let (mut one, mut two) = (lab.client(), lab.client());
    for client in [&mut one, &mut two] {
        say(client, "1", &hello);
        next(client).await;
    }
    lab.registry.leave(one.number).await;
    assert_eq!(count(&lab.notes.ended), 0);
    lab.notes.busy.store(true, Ordering::SeqCst);
    lab.registry.leave(two.number).await;
    assert_eq!(count(&lab.notes.ended), 0);
    let mut three = lab.client();
    say(&mut three, "1", &hello);
    next(&mut three).await;
    assert_eq!(count(&lab.notes.built), 1);
    lab.notes.busy.store(false, Ordering::SeqCst);
    three.leave();
    until("the last one leaves", || count(&lab.notes.ended) == 1).await;
    lab.end().await;
}

#[tokio::test]
async fn a_request_is_finished_although_its_client_left() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    say(&mut client, "1", &frame("fake.wait", &json!({})));
    until("it is built", || count(&lab.notes.built) == 1).await;
    client.leave();
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(count(&lab.notes.ended), 0);
    lab.notes.go.notify_one();
    until("it ends", || count(&lab.notes.ended) == 1).await;
    assert_eq!(*lab.notes.said.lock().unwrap(), [json!("waited")]);
    lab.end().await;
}

#[tokio::test]
async fn an_upload_goes_with_the_request_that_names_it() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    let part = |id: &str, bytes: usize| json!({ "type": "upload", "uploadId": id, "data": STANDARD.encode(vec![7; bytes]) });
    for (id, bytes) in [("a", 3), ("b", 5), ("a", 4)] {
        assert_eq!(
            say(&mut client, "u", &part(id, bytes)).unwrap()["type"],
            "ack"
        );
    }
    let count = |id: &str| frame("fake.count", &json!({ "upload": id }));
    say(&mut client, "1", &count("a"));
    assert_eq!(next(&mut client).await["data"], 7);
    assert_eq!(
        say(&mut client, "2", &count("a")).unwrap()["message"],
        NO_UPLOAD
    );
    let large = part("c", MAX_UPLOAD_BYTES + 1);
    assert_eq!(say(&mut client, "u", &large).unwrap()["message"], TOO_LARGE);
    // A new one makes place by dropping the oldest.
    say(&mut client, "u", &part("d", MAX_UPLOAD_BYTES));
    assert_eq!(
        say(&mut client, "3", &count("b")).unwrap()["message"],
        NO_UPLOAD
    );
    lab.end().await;
}

#[tokio::test]
async fn too_much_data_is_refused_not_sent() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    say(&mut client, "1", &frame("fake.much", &json!({})));
    assert_eq!(next(&mut client).await["type"], "refused");
    lab.end().await;
}

#[tokio::test]
async fn a_feature_that_panics_refuses_and_goes_on() {
    let lab = Lab::new().await;
    let mut client = lab.client();
    say(&mut client, "1", &frame("fake.panic", &json!({})));
    assert_eq!(next(&mut client).await["type"], "refused");
    say(&mut client, "2", &frame("fake.say", &json!("still here")));
    assert_eq!(next(&mut client).await["data"], "still here");
    let open = json!({ "type": "open", "topic": "fake.panic", "params": {} });
    say(&mut client, "t", &open);
    assert_eq!(next(&mut client).await["type"], "push");
    assert_eq!(next(&mut client).await["type"], "closed");
    lab.end().await;
}
