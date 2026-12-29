//! The desk of the service: the list, what is answered there, and the pages on it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{Service, lock, now_ms};
use crate::contract::desk::{self as wire, Item, Kind};
use crate::desk::{DROP, Desk, page_file};
use crate::lavish;
use crate::store;
use crate::wire::Command;

const FILE: &str = "desk.json";
const PAUSE: Duration = Duration::from_millis(500);
/// Where the server shows the pages of the desk: only to a frame.
pub const PAGES: &str = "/orchestra-page/";
const MAX_WORDS: usize = 8 * 1024;
const GONE: &str = "Mục này không còn chờ nữa";
const EMPTY: &str = "Chưa có câu trả lời";
const TOO_LONG: &str = "Dài quá, rút ngắn lại";
const PRESS_THERE: &str = "Chạy kế hoạch bằng nút trong chính kế hoạch";

/// The list, and the secret names its pages are shown under: new at every start of the app.
#[derive(Debug, Default)]
pub(super) struct Held {
    desk: Desk,
    /// By conductor and file.
    keys: HashMap<(String, String), String>,
    /// What is being answered right now: the second press comes too late.
    answering: HashSet<String>,
}

/// `file` is that of the conductors.
pub(super) fn load(file: &Path) -> Held {
    let text = std::fs::read(file.with_file_name(FILE)).ok();
    let desk = text.and_then(|text| serde_json::from_slice(&text).ok());
    Held {
        desk: desk.unwrap_or_default(),
        keys: HashMap::new(),
        answering: HashSet::new(),
    }
}

impl Service {
    /// Everything that waits for the user.
    #[must_use]
    pub fn desk(&self) -> wire::Desk {
        let state = lock(&self.state);
        let mut held = lock(&self.desk);
        let Held { desk, keys, .. } = &mut *held;
        // An address goes with its page.
        keys.retain(|(owner, file), _| {
            let mut all = state.conductors.iter().filter(|one| one.id() == owner);
            all.any(|one| one.pages().iter().any(|page| page.named.file == *file))
        });
        for one in &state.conductors {
            for page in one.pages() {
                let named = (one.id().to_owned(), page.named.file.clone());
                keys.entry(named)
                    .or_insert_with(|| pa_os::system::random_uuid().unwrap_or_default());
            }
        }
        let url = |owner: &str, file: &str| {
            let named = (owner.to_owned(), file.to_owned());
            let key = keys.get(&named).map_or("", String::as_str);
            format!("{PAGES}{key}/{}", file.replace(' ', "%20"))
        };
        let items = desk.items(&state.conductors, &url, now_ms());
        wire::Desk { items }
    }

    /// The project and its folder of pages the secret name `key` stands for.
    #[must_use]
    pub fn page_folder(&self, key: &str) -> Option<(PathBuf, PathBuf)> {
        let held = lock(&self.desk);
        let named = held
            .keys
            .iter()
            .find(|(_, one)| !key.is_empty() && *one == key);
        let owner = named?.0.0.clone();
        drop(held);
        let state = lock(&self.state);
        let owner = state.conductors.iter().find(|one| one.id() == owner)?;
        let folder = PathBuf::from(owner.folder());
        Some((folder.clone(), folder.join(lavish::FOLDER)))
    }

    fn on_desk(&self, id: &str) -> Result<(Item, Vec<Item>), String> {
        let items = self.desk().items;
        let found = items.iter().find(|item| item.id == id).cloned();
        Ok((found.ok_or(GONE)?, items))
    }

    /// Whether the program itself still waits for the answer: else it is told in words.
    fn waits(&self, item: &Item, ask: &str) -> bool {
        let state = lock(&self.state);
        let owner = state.conductors.iter().find(|one| one.id() == item.owner);
        owner.is_some_and(|one| one.open_asks().any(|(open, _)| open.id == ask))
    }

    /// Answers one item, and only that.
    ///
    /// # Errors
    /// It waits no longer, or its asker refuses the answer: why, for the user.
    pub async fn answer_desk(
        self: &Arc<Self>,
        id: &str,
        values: Vec<String>,
    ) -> Result<(), String> {
        if !lock(&self.desk).answering.insert(id.to_owned()) {
            return Err(GONE.to_owned());
        }
        let _press = Press(self, id);
        self.answer_one(id, values).await
    }

    async fn answer_one(self: &Arc<Self>, id: &str, values: Vec<String>) -> Result<(), String> {
        let (item, _) = self.on_desk(id)?;
        let values: Vec<String> = values
            .into_iter()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .collect();
        let said = values.join(", ");
        if said.is_empty() {
            return Err(EMPTY.to_owned());
        }
        if said.len() > MAX_WORDS {
            return Err(TOO_LONG.to_owned());
        }
        let owner = item.owner.clone();
        let own = item.id.strip_prefix(&format!("{owner}/")).unwrap_or(id);
        let command = match item.kind {
            Kind::Plan if said == DROP => Command::DropPlan {
                id: owner,
                plan_id: own.to_owned(),
            },
            Kind::Plan => return Err(PRESS_THERE.to_owned()),
            Kind::Question | Kind::Permission if self.waits(&item, own) => Command::Answer {
                id: owner,
                ask_id: own.to_owned(),
                values,
            },
            _ => Command::Send {
                id: owner,
                text: answer_words(&item, &values),
                job_id: None,
            },
        };
        self.run(command).await?;
        self.done_with(&item);
        Ok(())
    }

    fn done_with(self: &Arc<Self>, item: &Item) {
        if let Some(file) = page_file(item) {
            // Also of the worker that drew it: it was one question.
            let mut state = lock(&self.state);
            let theirs = state.conductors.iter_mut().filter(|one| {
                one.id() == item.owner || one.is_worker() && one.parent() == Some(&item.owner)
            });
            theirs.for_each(|one| one.drop_page(file));
            drop(state);
            self.unsaved.notify_one();
        }
        lock(&self.desk).desk.forget(&item.id);
        self.ring();
    }

    /// Asks the asker about an item, which stays.
    ///
    /// # Errors
    /// It waits no longer, or its asker takes no words now: why, for the user.
    pub async fn ask_back(self: &Arc<Self>, id: &str, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EMPTY.to_owned());
        }
        if text.len() > MAX_WORDS {
            return Err(TOO_LONG.to_owned());
        }
        let (item, items) = self.on_desk(id)?;
        let mark = {
            let state = lock(&self.state);
            let asker = state.conductors.iter().find(|one| one.id() == item.owner);
            asker.ok_or(GONE)?.mark()
        };
        // Noted before it goes out: the answer may be back before this is.
        let before = lock(&self.desk)
            .desk
            .ask_back(&item, &items, (mark, text, now_ms()));
        let sent = self.send_back(&item, text).await;
        if sent.is_err() {
            lock(&self.desk).desk.take_back(&item.id, before);
        }
        self.ring();
        sent
    }

    async fn send_back(self: &Arc<Self>, item: &Item, text: &str) -> Result<(), String> {
        let words = back_words(item, text);
        let own = item.id.strip_prefix(&format!("{}/", item.owner));
        let own = own.unwrap_or(&item.id);
        if matches!(item.kind, Kind::Question | Kind::Permission) && self.waits(item, own) {
            self.check_session(&item.owner).await?;
            return self.with(&item.owner, |one, now| one.ask_back(own, &words, text, now));
        }
        self.run(Command::Send {
            id: item.owner.clone(),
            text: words,
            job_id: None,
        })
        .await
    }

    /// Puts an item to the end, or back.
    ///
    /// # Errors
    /// It waits no longer.
    pub fn put_off(&self, id: &str, on: bool) -> Result<(), String> {
        self.on_desk(id)?;
        lock(&self.desk).desk.put_off(id, on);
        self.ring();
        Ok(())
    }
}

/// An answer on its way, also one whose sender goes before it is out.
struct Press<'a>(&'a Service, &'a str);

impl Drop for Press<'_> {
    fn drop(&mut self) {
        lock(&self.0.desk).answering.remove(self.1);
    }
}

fn answer_words(item: &Item, values: &[String]) -> String {
    let label = |value: &String| {
        let known = item.options.iter().find(|option| option.value == *value);
        known.map_or_else(|| value.clone(), |option| option.label.clone())
    };
    let said: Vec<String> = values.iter().map(label).collect();
    let about = match &item.page {
        Some(page) if item.text.is_empty() => &page.title,
        _ => &item.text,
    };
    format!("(Bàn trả lời) «{about}»: {}", said.join(", "))
}

fn back_words(item: &Item, text: &str) -> String {
    let again = match item.kind {
        Kind::Question => {
            "Trả lời ngắn gọn trước, rồi hỏi lại câu đó bằng AskUserQuestion (đổi lựa chọn nếu cần); chưa tự quyết"
        }
        Kind::Permission => "Trả lời ngắn gọn trước; vẫn cần thì chạy lại đúng lệnh đó để xin lại",
        Kind::Plan => "Trả lời ngắn gọn; kế hoạch vẫn chờ, chỉ in lại khi phải đổi",
        Kind::Choice => "Trả lời ngắn gọn, rồi đưa lại các lựa chọn bằng AskUserQuestion",
        Kind::Page => "Trả lời ngắn gọn; sửa trang và nêu lại nếu cần",
    };
    format!(
        "(Bàn trả lời) Người dùng hỏi lại về «{}»: {text}\n{again}.",
        item.text
    )
}

/// Keeps the file as the list is, until the shutdown drops the task.
pub(super) async fn keep(service: Arc<Service>) {
    let mut changes = service.changes();
    let mut saved = lock(&service.desk).desk.clone();
    loop {
        let _ = service.desk();
        let now = lock(&service.desk).desk.clone();
        if now != saved {
            write(&service, &now).await;
            saved = now;
        }
        if changes.changed().await.is_err() {
            return;
        }
        tokio::time::sleep(PAUSE).await;
    }
}

pub(super) async fn write(service: &Service, desk: &Desk) {
    let Ok(text) = serde_json::to_string(desk) else {
        return;
    };
    let path = service.beside(FILE);
    let written = tokio::task::spawn_blocking(move || store::put(&path, &text)).await;
    if let Ok(Err(error)) = written {
        eprintln!("[Orchestra] could not write {FILE}: {error}");
    }
}

/// The last word of the file as the app closes.
pub(super) async fn close(service: &Service) {
    let _ = service.desk();
    let now = lock(&service.desk).desk.clone();
    write(service, &now).await;
}
