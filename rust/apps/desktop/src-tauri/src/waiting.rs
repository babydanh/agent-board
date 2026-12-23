//! Tells the user that a question started to wait, for when the window is closed or behind others.

use std::collections::HashSet;
use std::sync::Weak;
use std::time::Duration;

use pa_orchestra::service::Service;
use pa_orchestra::wire::{Ask, Orchestra};
use pa_server::orchestra::redact;

/// How often a busy app is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const MAX_BODY_CHARS: usize = 160;

/// What a notification says. Never what a question would run or touch: it stays on the screen of
/// Windows after the app has closed.
#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// The questions that wait, to tell the new ones apart.
#[derive(Debug, Default)]
pub struct Waiting {
    /// Conductor and question.
    known: HashSet<(String, String)>,
}

impl Waiting {
    /// The questions that came since the last look. One that is gone may be told again.
    pub fn look(&mut self, orchestras: &[Orchestra]) -> Vec<Notice> {
        let mut now = HashSet::new();
        let mut told = Vec::new();
        for (orchestra, ask, about) in orchestras.iter().flat_map(questions) {
            let question = (orchestra.id.clone(), ask.id.clone());
            if !self.known.contains(&question) {
                // Each on its own: a title like "token" would hide the start of the question.
                let body = about.map_or_else(String::new, |title| format!("{}: ", redact(title)));
                told.push(Notice {
                    title: format!("{} đang chờ bạn", orchestra.name),
                    body: (body + &redact(&ask.text))
                        .chars()
                        .take(MAX_BODY_CHARS)
                        .collect(),
                });
            }
            now.insert(question);
        }
        self.known = now;
        told
    }
}

/// The open questions of a conductor, each with the job it is about.
fn questions(orchestra: &Orchestra) -> impl Iterator<Item = (&Orchestra, &Ask, Option<&String>)> {
    let own = orchestra.ask.iter().map(|ask| (ask, None));
    let jobs = orchestra
        .jobs
        .iter()
        .filter_map(|job| Some((job.ask.as_ref()?, Some(&job.title))));
    own.chain(jobs)
        .map(move |(ask, about)| (orchestra, ask, about))
}

/// Tells every new question until the server is gone, which holding only a [`Weak`] lets happen.
pub async fn watch(service: Weak<Service>, tell: impl Fn(Notice)) {
    let Some(mut changes) = service.upgrade().map(|service| service.changes()) else {
        return;
    };
    let mut waiting = Waiting::default();
    while let Some(orchestras) = service.upgrade().map(|service| service.orchestras()) {
        waiting.look(&orchestras).into_iter().for_each(&tell);
        tokio::time::sleep(LOOK_EVERY).await;
        if changes.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orchestra(asks: &[&str], job_asks: &[&str]) -> Orchestra {
        let ask = |id: &&str| {
            serde_json::json!({ "id": id, "kind": "permission", "text": "Cho chạy lệnh này?",
                "detail": "git push --token hunter2", "options": [], "multi": false })
        };
        let jobs: Vec<_> = job_asks
            .iter()
            .map(|id| {
                serde_json::json!({ "id": format!("job-{id}"), "title": "Sửa lưu", "after": [],
                    "state": "ask", "tail": [], "ask": ask(id) })
            })
            .collect();
        serde_json::from_value(
            serde_json::json!({ "id": "o1", "name": "Cáo", "folder": "C:/w",
            "look": 0, "state": "asking", "ask": asks.first().map(ask), "jobs": jobs, "chat": [] }),
        )
        .unwrap()
    }

    #[test]
    fn a_question_is_told_once_until_it_is_asked_anew() {
        let mut waiting = Waiting::default();
        let asking = [orchestra(&["a1"], &[])];
        assert_eq!(waiting.look(&asking).len(), 1);
        assert_eq!(waiting.look(&asking), []);
        assert_eq!(waiting.look(&[orchestra(&[], &[])]), []);
        assert_eq!(waiting.look(&asking).len(), 1);
    }

    #[test]
    fn the_questions_of_jobs_are_told_too() {
        let mut waiting = Waiting::default();
        waiting.look(&[orchestra(&["a1"], &[])]);
        let told = waiting.look(&[orchestra(&["a1"], &["a2", "a3"])]);
        assert_eq!(told.len(), 2);
        assert_eq!(told[0].title, "Cáo đang chờ bạn");
        assert_eq!(told[0].body, "Sửa lưu: Cho chạy lệnh này?");
    }

    #[test]
    fn what_a_question_would_run_stays_in_the_app() {
        let told = Waiting::default().look(&[orchestra(&["a1"], &["a2"])]);
        assert_eq!(told.len(), 2);
        assert!(told.iter().all(|notice| !notice.body.contains("hunter2")));
    }

    #[test]
    fn a_secret_in_a_question_is_hidden_before_it_is_cut() {
        let key = format!("ghp_{}", "b2".repeat(15));
        let mut asking = orchestra(&["a1"], &["a2"]);
        let padding = "x".repeat(MAX_BODY_CHARS - 20);
        asking.ask.as_mut().unwrap().text = format!("{padding} {key}");
        asking.jobs[0].title = format!("Dùng {key}");
        let told = Waiting::default().look(&[asking]);
        assert_eq!(told[0].body, format!("{padding} [đã che]"));
        assert_eq!(told[1].body, "Dùng [đã che]: Cho chạy lệnh này?");
    }

    #[test]
    fn the_watch_ends_with_the_server() {
        let root = std::env::temp_dir().join(format!("orchestra-watch-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let config = pa_server::orchestra::Config::new(root.clone(), root.clone());
        let ended = tauri::async_runtime::block_on(async {
            let server = pa_server::orchestra::serve(config).await.unwrap();
            let service = std::sync::Arc::downgrade(server.service());
            let watching = tauri::async_runtime::spawn(watch(service, |_| {}));
            server.shutdown().await;
            tokio::time::timeout(Duration::from_secs(10), watching).await
        });
        let _ = std::fs::remove_dir_all(&root);
        assert!(ended.is_ok());
    }
}
