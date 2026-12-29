//! The desk: all that waits for the user in one list, answered there or asked back about.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::contract::desk::{Item, Kind};
use pa_orchestra::service::{Config, PAGES, Service};
use pa_orchestra::wire::{ChatBody, Command};
use serde_json::{Value, json};

struct Lab {
    root: PathBuf,
    service: Arc<Service>,
    made: usize,
}

async fn start(root: &Path) -> Arc<Service> {
    let config = || Config {
        file: root.join("home").join("orchestra.json"),
        claude: env!("CARGO_BIN_EXE_pa-fake-claude").into(),
        extra_args: Vec::new(),
        idle: Duration::from_mins(1),
        omp: None,
        sessions: None,
    };
    for _ in 0..100 {
        if let Ok(service) = Service::start(config()).await {
            return service;
        }
        // A test beside this one may hold the lock between its fork and its exec.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Service::start(config()).await.unwrap()
}

fn said(text: &str) -> Value {
    json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": text }] } })
}

fn question(id: &str, text: &str) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": { "subtype": "can_use_tool",
        "tool_name": "AskUserQuestion", "tool_use_id": id, "requires_user_interaction": true, "input": { "questions": [{
            "question": text, "multiSelect": false,
            "options": [{ "label": "Xanh", "description": "như cũ" }, { "label": "Đỏ" }] }] } } })
}

fn over() -> Value {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" })
}

impl Lab {
    async fn new() -> Self {
        let id = pa_os::system::random_uuid().unwrap();
        let root = std::env::temp_dir().join(format!("pa-orchestra-desk-{id}"));
        std::fs::create_dir_all(&root).unwrap();
        let service = start(&root).await;
        Self {
            root,
            service,
            made: 0,
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// A new conductor whose program prints `lines`, waiting for an answer after each question.
    async fn play(&mut self, name: &str, lines: &[Value]) -> String {
        std::fs::create_dir_all(self.folder(name)).unwrap();
        self.service
            .run(Command::Create {
                name: name.to_owned(),
                folder: self.folder(name).to_string_lossy().into_owned(),
                engine: None,
                account: None,
                machine: None,
                model: None,
                mode: None,
            })
            .await
            .unwrap();
        self.made += 1;
        let id = format!("o{}", self.made);
        let file = self.root.join(format!("{name}.jsonl"));
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(&file, lines.join("\n")).unwrap();
        self.send(&id, &format!("REPLAY {}", file.display())).await;
        id
    }

    async fn send(&self, id: &str, text: &str) {
        let (id, text) = (id.to_owned(), text.to_owned());
        let job_id = None;
        self.service
            .run(Command::Send { id, text, job_id })
            .await
            .unwrap();
    }

    async fn until(&self, what: &str, done: impl Fn(&[Item]) -> bool) -> Vec<Item> {
        for _ in 0..500 {
            let items = self.service.desk().items;
            if done(&items) {
                return items;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{what}: {:#?}", self.service.desk().items);
    }

    fn answers(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder(name).join("answers.log")).unwrap_or_default()
    }

    async fn restart(&mut self) {
        self.service.shutdown().await;
        self.service = start(&self.root).await;
    }

    async fn end(self) {
        self.service.shutdown().await;
        std::fs::remove_dir_all(self.root).unwrap();
    }
}

fn kinds(items: &[Item]) -> Vec<Kind> {
    items.iter().map(|item| item.kind).collect()
}

const PLAN: &str =
    "```plan\n{\"goal\":\"Đăng nhập lại được\",\"parts\":[{\"id\":\"1\",\"title\":\"Sửa\"}]}\n```";
const CHOICE: &str = "Mình có hai hướng.\nBạn chọn hướng nào?\nA. Sửa ngay\nB. Để sau";
const PAGE: &str = "Đã vẽ xong.\n```lavish\n{\"file\":\"hai ban.html\",\"title\":\"Hai bản\",\"question\":\"Lấy bản nào?\"}\n```";

#[tokio::test(flavor = "multi_thread")]
async fn all_that_waits_is_one_list_and_survives_a_restart() {
    let mut lab = Lab::new().await;
    lab.play("Hỏi", &[question("q1", "Màu gì?"), over()]).await;
    let command = json!({ "type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "u1",
        "input": { "command": "gh pr merge 1" } } });
    lab.play("Phép", &[command, over()]).await;
    lab.play("Lịch", &[said(PLAN), over()]).await;
    lab.play("Chọn", &[said(CHOICE), over()]).await;
    lab.play("Trang", &[said(PAGE), over()]).await;
    let items = lab.until("all five", |items| items.len() == 5).await;
    for kind in [
        Kind::Question,
        Kind::Permission,
        Kind::Plan,
        Kind::Choice,
        Kind::Page,
    ] {
        assert_eq!(kinds(&items).iter().filter(|one| **one == kind).count(), 1);
    }
    let of = |kind: Kind| items.iter().find(|item| item.kind == kind).unwrap();
    assert_eq!(of(Kind::Question).text, "Màu gì?");
    assert_eq!(of(Kind::Question).project, "Hỏi");
    let command = of(Kind::Permission).detail.as_deref();
    assert_eq!(command, Some("gh pr merge 1"));
    assert_eq!(of(Kind::Plan).text, "Đăng nhập lại được");
    assert_eq!(of(Kind::Choice).options[1].label, "B. Để sau");
    let page = of(Kind::Page).page.as_ref().unwrap();
    assert_eq!(page.title, "Hai bản");
    assert!(page.url.starts_with(PAGES) && page.url.ends_with("/hai%20ban.html"));
    // The words of the talk are without the block.
    let talk = serde_json::to_string(&lab.service.orchestra("o5").unwrap().chat).unwrap();
    assert!(talk.contains("Đã vẽ xong") && !talk.contains("lavish"));
    // One that is put off goes last.
    let kept = items.iter().find(|item| item.kind != Kind::Permission);
    let first = kept.unwrap().id.clone();
    lab.service.put_off(&first, true).unwrap();
    assert_eq!(lab.service.desk().items[4].id, first);

    lab.restart().await;
    let again = lab.service.desk().items;
    // What a program asked to run is asked anew when it runs again.
    let mut before: Vec<_> = items
        .iter()
        .filter(|item| item.kind != Kind::Permission)
        .map(|item| (item.id.clone(), item.since, item.text.clone()))
        .collect();
    let mut after: Vec<_> = again
        .iter()
        .map(|item| (item.id.clone(), item.since, item.text.clone()))
        .collect();
    before.sort();
    after.sort();
    assert_eq!(before, after);
    assert_eq!(again.iter().filter(|item| item.later).count(), 1);
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_reaches_who_asked_and_only_once() {
    let mut lab = Lab::new().await;
    lab.play("Hỏi", &[question("q1", "Màu gì?"), over()]).await;
    lab.play("Chọn", &[said(CHOICE), over()]).await;
    lab.play("Trang", &[said(PAGE), over()]).await;
    lab.play("Lịch", &[said(PLAN), over()]).await;
    let items = lab.until("all", |items| items.len() == 4).await;
    let id = |kind: Kind| items.iter().find(|item| item.kind == kind).unwrap();
    let service = &lab.service;
    let answer = |kind: Kind, words: &str| {
        let (id, words) = (id(kind).id.clone(), vec![words.to_owned()]);
        async move { service.answer_desk(&id, words).await }
    };
    assert!(answer(Kind::Question, "  ").await.is_err());
    assert!(answer(Kind::Plan, "run").await.is_err());
    assert_eq!(service.desk().items.len(), 4);
    answer(Kind::Question, "Đỏ").await.unwrap();
    assert!(answer(Kind::Question, "Xanh").await.is_err());
    answer(Kind::Choice, "B").await.unwrap();
    assert!(answer(Kind::Choice, "A").await.is_err());
    answer(Kind::Page, "Bản hai").await.unwrap();
    answer(Kind::Plan, "drop").await.unwrap();
    lab.until("nothing", <[Item]>::is_empty).await;
    for _ in 0..100 {
        if lab.answers("Hỏi").contains("Đỏ") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(lab.answers("Hỏi").contains("Đỏ"));
    assert!(
        !lab.answers("Hỏi")
            .contains("\"answers\":{\"Màu gì?\":\"Xanh\"")
    );
    let talk = |id: &str| serde_json::to_string(&lab.service.orchestra(id).unwrap().chat).unwrap();
    assert!(talk("o2").contains("B. Để sau"));
    assert!(talk("o3").contains("Bản hai"));
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_answered_elsewhere_leaves_the_desk() {
    let mut lab = Lab::new().await;
    lab.play("Hỏi", &[question("q1", "Màu gì?"), over()]).await;
    lab.play("Chọn", &[said(CHOICE), over()]).await;
    let items = lab.until("both", |items| items.len() == 2).await;
    let asked = items.iter().find(|item| item.kind == Kind::Question);
    let ask_id = asked.unwrap().id.split_once('/').unwrap().1.to_owned();
    let (id, values) = ("o1".to_owned(), vec!["Xanh".to_owned()]);
    let answer = Command::Answer { id, ask_id, values };
    lab.service.run(answer).await.unwrap();
    lab.send("o2", "ECHO thôi, làm A").await;
    lab.until("nothing", <[Item]>::is_empty).await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_back_reaches_a_program_that_stands_still_and_the_item_stays() {
    let mut lab = Lab::new().await;
    let reply = said("Xanh thì khỏi sửa logo.");
    lab.play("Hỏi", &[question("q1", "Màu gì?"), reply.clone(), over()])
        .await;
    let again = question("q2", "Vậy lấy màu nào?");
    lab.play(
        "Lại",
        &[question("q1", "Màu gì?"), reply.clone(), again, over()],
    )
    .await;
    let items = lab.until("both", |items| items.len() == 2).await;
    let id = |owner: &str| {
        let found = items.iter().find(|item| item.owner == owner);
        found.unwrap().id.clone()
    };
    assert!(lab.service.ask_back(&id("o1"), " ").await.is_err());
    for owner in ["o1", "o2"] {
        let id = id(owner);
        let back = lab.service.ask_back(&id, "Khác nhau chỗ nào?");
        back.await.unwrap();
    }
    // Asked anew, it takes the place of the old one; answered in words, the old one stays with them.
    let items = lab
        .until("both answered", |items| {
            let anew = items.iter().any(|item| item.text == "Vậy lấy màu nào?");
            anew && items.len() == 2 && items.iter().all(|item| item.asked_back.is_none())
        })
        .await;
    assert!(lab.answers("Hỏi").contains("Khác nhau chỗ nào?"));
    let old = items.iter().find(|item| item.owner == "o1").unwrap();
    assert_eq!((old.id.clone(), old.text.as_str()), (id("o1"), "Màu gì?"));
    assert_eq!(old.detail.as_deref(), Some("Xanh thì khỏi sửa logo."));
    assert_eq!(old.options.len(), 2);
    // It outlives the app, and is answered in words now that nobody stands still for it.
    lab.restart().await;
    assert_eq!(lab.service.desk().items.len(), 2);
    let answered = lab
        .service
        .answer_desk(&id("o1"), vec!["Đỏ".to_owned()])
        .await;
    answered.unwrap();
    let left = lab.until("one", |items| items.len() == 1).await;
    assert_eq!(left[0].owner, "o2");
    let talk = serde_json::to_string(&lab.service.orchestra("o1").unwrap().chat).unwrap();
    assert!(talk.contains("«Màu gì?»: Đỏ"), "{talk}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_back_wakes_one_that_rests() {
    let mut lab = Lab::new().await;
    lab.play("Chọn", &[said(CHOICE), over()]).await;
    let items = lab.until("one", |items| items.len() == 1).await;
    let id = &items[0].id;
    let back = lab.service.ask_back(id, "Hướng nào rẻ hơn?");
    back.await.unwrap();
    let asked = lab
        .until("its answer", |items| {
            items.len() == 1 && items[0].asked_back.is_none()
        })
        .await;
    assert_eq!((&asked[0].id, asked[0].options.len()), (id, 2));
    assert_eq!(asked[0].detail.as_deref(), Some("Đã nhận"));
    // The user goes on in the talk itself: nothing waits here any more.
    lab.send("o1", "ECHO làm A đi").await;
    lab.until("nothing", <[Item]>::is_empty).await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_named_again_is_another_item() {
    let mut lab = Lab::new().await;
    let again = PAGE.replace("Lấy bản nào?", "Xoá bản cũ nhé?");
    lab.play("Trang", &[said(PAGE), over()]).await;
    let old = lab.until("one", |items| items.len() == 1).await;
    let file = lab.root.join("again.jsonl");
    std::fs::write(&file, format!("{}\n{}", said(&again), over())).unwrap();
    lab.send("o1", &format!("REPLAY {}", file.display())).await;
    let new = lab
        .until("the new one", |items| items[0].text == "Xoá bản cũ nhé?")
        .await;
    assert_eq!(new.len(), 1);
    let late = lab.service.answer_desk(&old[0].id, vec!["Ừ".to_owned()]);
    assert!(late.await.is_err());
    lab.service
        .answer_desk(&new[0].id, vec!["Ừ".to_owned()])
        .await
        .unwrap();
    lab.until("nothing", <[Item]>::is_empty).await;
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_is_found_by_its_secret_name_only_while_its_conductor_is_there() {
    let mut lab = Lab::new().await;
    lab.play("Trang", &[said(PAGE), over()]).await;
    let items = lab.until("one", |items| items.len() == 1).await;
    let url = &items[0].page.as_ref().unwrap().url;
    let key = url.strip_prefix(PAGES).unwrap().split('/').next().unwrap();
    assert!(key.len() > 30);
    let (project, folder) = lab.service.page_folder(key).unwrap();
    assert_eq!(project, lab.folder("Trang"));
    assert_eq!(folder, lab.folder("Trang").join(".lavish"));
    for wrong in ["", "o1", &key[1..]] {
        assert!(lab.service.page_folder(wrong).is_none());
    }
    let id = "o1".to_owned();
    lab.service.run(Command::Remove { id }).await.unwrap();
    assert!(lab.service.page_folder(key).is_none());
    assert_eq!(lab.service.desk().items, []);
    lab.end().await;
}

/// Two devices, or a double press: whoever asked gets one answer.
#[tokio::test(flavor = "multi_thread")]
async fn two_answers_at_once_send_one() {
    let mut lab = Lab::new().await;
    lab.play("Trang", &[said(PAGE), over()]).await;
    let items = lab.until("one", |items| items.len() == 1).await;
    let id = &items[0].id;
    let all = 8;
    let start = Arc::new(tokio::sync::Barrier::new(all));
    let presses = (0..all).map(|at| {
        let (service, id, start) = (lab.service.clone(), id.clone(), start.clone());
        tokio::spawn(async move {
            start.wait().await;
            service.answer_desk(&id, vec![format!("Bản {at}")]).await
        })
    });
    let mut taken = 0;
    for press in presses.collect::<Vec<_>>() {
        taken += usize::from(press.await.unwrap().is_ok());
    }
    assert_eq!(taken, 1);
    let answered = |body: &ChatBody| matches!(body, ChatBody::User { text } if text.starts_with("(Bàn trả lời)"));
    let chat = &lab.service.orchestras()[0].chat;
    assert_eq!(chat.iter().filter(|item| answered(&item.body)).count(), 1);
    lab.end().await;
}
