//! Tells the user that a question waits or that parts are over, whatever the window shows.

use std::collections::{HashMap, HashSet};
use std::sync::Weak;
use std::time::{Duration, Instant};

use pa_orchestra::service::Service;
use pa_orchestra::wire::{JobState, Orchestra};
use pa_server::orchestra::redact;

/// How often a busy app is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How long a question may wait before the user is told of it a second time.
const REMIND_AFTER: Duration = Duration::from_mins(2);
/// How often a quiet app is looked at: nothing changes while a question waits.
const LOOK_QUIET: Duration = Duration::from_secs(30);
const MAX_BODY_CHARS: usize = 160;

/// What a notification says. Never what a question would run or touch: it stays on the screen of
/// Windows after the app has closed.
#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// Shown though the user has the window in front.
    pub in_front: bool,
}

/// A question that waits: since when, and whether the user was reminded of it.
#[derive(Debug)]
struct Open {
    since: Instant,
    reminded: bool,
}

/// What was seen at the last look, to tell what is new.
#[derive(Debug, Default)]
pub struct Waiting {
    /// Conductor and question.
    known: HashMap<(String, String), Open>,
    /// Conductor and job, for the jobs that were not over.
    going: HashSet<(String, String)>,
}

impl Waiting {
    /// What came since the last look: questions, those left unanswered, and what is over. A
    /// question that is gone may be told again.
    pub fn look(&mut self, orchestras: &[Orchestra], now: Instant) -> Vec<Notice> {
        let mut open = HashMap::new();
        let mut told = Vec::new();
        for (orchestra, id, text, about) in orchestras.iter().flat_map(questions) {
            let question = (orchestra.id.clone(), id.to_owned());
            let known = self.known.remove(&question);
            let late = known
                .as_ref()
                .is_some_and(|one| !one.reminded && now - one.since >= REMIND_AFTER);
            if known.is_none() || late {
                // Each on its own: a title like "token" would hide the start of the question.
                let body = about.map_or_else(String::new, |title| format!("{}: ", redact(title)));
                let still = if late { "vẫn " } else { "" };
                told.push(Notice {
                    title: format!("{} {still}đang chờ bạn", orchestra.name),
                    body: cut(&(body + &redact(text))),
                    in_front: late,
                });
            }
            let mut one = known.unwrap_or(Open {
                since: now,
                reminded: false,
            });
            one.reminded |= late;
            open.insert(question, one);
        }
        self.known = open;
        told.extend(orchestras.iter().filter_map(|one| self.ended(one)));
        self.going = orchestras
            .iter()
            .flat_map(|one| one.jobs.iter().map(move |job| (one, job)))
            .filter(|(_, job)| goes_on(job.state))
            .map(|(one, job)| (one.id.clone(), job.id.clone()))
            .collect();
        told
    }

    /// One notice for the parts of a project that ended since the last look.
    fn ended(&self, orchestra: &Orchestra) -> Option<Notice> {
        let titles = |state: JobState| -> Vec<String> {
            let jobs = orchestra.jobs.iter().filter(|job| {
                let key = (orchestra.id.clone(), job.id.clone());
                job.state == state && self.going.contains(&key)
            });
            jobs.map(|job| redact(&job.title)).collect()
        };
        let ended = [
            ("xong", "Xong", titles(JobState::Done)),
            ("hỏng", "Hỏng", titles(JobState::Failed)),
        ];
        let some = || ended.iter().filter(|(.., titles)| !titles.is_empty());
        some().next()?;
        let counts: Vec<String> = some()
            .map(|(word, _, titles)| format!("{} việc {word}", titles.len()))
            .collect();
        let names: Vec<String> = some()
            .map(|(_, word, titles)| format!("{word}: {}.", titles.join(", ")))
            .collect();
        let left = orchestra.jobs.iter().filter(|job| goes_on(job.state));
        let left = match left.count() {
            0 => "Không còn việc nào chạy hay chờ.".to_owned(),
            left => format!("Còn {left} việc."),
        };
        Some(Notice {
            title: format!("{}: {}", orchestra.name, counts.join(", ")),
            body: format!("{} {left}", cut(&names.join(" "))),
            in_front: true,
        })
    }
}

fn goes_on(state: JobState) -> bool {
    matches!(state, JobState::Wait | JobState::Run | JobState::Ask)
}

fn cut(text: &str) -> String {
    text.chars().take(MAX_BODY_CHARS).collect()
}

/// The open questions of a conductor: name, words and the job each is about. A part on another
/// machine that waits has no question here, only the reason why it stands.
fn questions(
    orchestra: &Orchestra,
) -> impl Iterator<Item = (&Orchestra, &str, &str, Option<&String>)> {
    let own = orchestra.ask.iter();
    let own = own.map(|ask| (ask.id.as_str(), ask.text.as_str(), None));
    let jobs = orchestra.jobs.iter().filter_map(|job| {
        let (id, text) = match &job.ask {
            Some(ask) => (&ask.id, &ask.text),
            None if job.state == JobState::Ask => (&job.id, job.reason.as_ref()?),
            None => return None,
        };
        Some((id.as_str(), text.as_str(), Some(&job.title)))
    });
    own.chain(jobs)
        .map(move |(id, text, about)| (orchestra, id, text, about))
}

/// Tells every new question until the server is gone, which holding only a [`Weak`] lets happen.
pub async fn watch(service: Weak<Service>, tell: impl Fn(Notice)) {
    let Some(mut changes) = service.upgrade().map(|service| service.changes()) else {
        return;
    };
    let mut waiting = Waiting::default();
    while let Some(orchestras) = service.upgrade().map(|service| service.orchestras()) {
        waiting
            .look(&orchestras, Instant::now())
            .into_iter()
            .for_each(&tell);
        tokio::time::sleep(LOOK_EVERY).await;
        // Quiet for so long is no error: a question may have to be told again.
        if let Ok(Err(_)) = tokio::time::timeout(LOOK_QUIET, changes.changed()).await {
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
    fn tc_news_03_a_worker_elsewhere_that_stopped_is_told_once() {
        let at_rest = |reason: &str| -> Orchestra {
            serde_json::from_value(
                serde_json::json!({ "id": "o1", "name": "Cáo", "folder": "C:/w",
                "look": 0, "state": "idle", "chat": [], "jobs": [{ "id": "j1", "title": "Sửa lưu",
                "after": [], "tail": [], "state": "ask", "machine": "danh4", "reason": reason }] }),
            )
            .unwrap()
        };
        let mut waiting = Waiting::default();
        let told = waiting.look(
            &[at_rest("Thợ đã dừng lượt mà chưa báo xong")],
            Instant::now(),
        );
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].title, "Cáo đang chờ bạn");
        assert_eq!(told[0].body, "Sửa lưu: Thợ đã dừng lượt mà chưa báo xong");
        let later = [at_rest(
            "Thợ đã dừng lượt mà chưa báo xong · máy đang im lặng",
        )];
        assert_eq!(waiting.look(&later, Instant::now()), [], "the same stop");
    }

    #[test]
    fn a_question_is_told_once_until_it_is_asked_anew() {
        let mut waiting = Waiting::default();
        let asking = [orchestra(&["a1"], &[])];
        assert_eq!(waiting.look(&asking, Instant::now()).len(), 1);
        assert_eq!(waiting.look(&asking, Instant::now()), []);
        assert_eq!(waiting.look(&[orchestra(&[], &[])], Instant::now()), []);
        assert_eq!(waiting.look(&asking, Instant::now()).len(), 1);
    }

    #[test]
    fn the_questions_of_jobs_are_told_too() {
        let mut waiting = Waiting::default();
        waiting.look(&[orchestra(&["a1"], &[])], Instant::now());
        let told = waiting.look(&[orchestra(&["a1"], &["a2", "a3"])], Instant::now());
        assert_eq!(told.len(), 2);
        assert_eq!(told[0].title, "Cáo đang chờ bạn");
        assert_eq!(told[0].body, "Sửa lưu: Cho chạy lệnh này?");
    }

    #[test]
    fn what_a_question_would_run_stays_in_the_app() {
        let told = Waiting::default().look(&[orchestra(&["a1"], &["a2"])], Instant::now());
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
        let told = Waiting::default().look(&[asking], Instant::now());
        assert_eq!(told[0].body, format!("{padding} [đã che]"));
        assert_eq!(told[1].body, "Dùng [đã che]: Cho chạy lệnh này?");
    }

    /// The states of the parts of a project, in order.
    fn parts(states: &[&str]) -> Orchestra {
        let jobs: Vec<_> = states
            .iter()
            .enumerate()
            .map(|(at, state)| {
                serde_json::json!({ "id": format!("j{at}"), "title": format!("Việc {at}"),
                    "after": [], "state": state, "tail": [] })
            })
            .collect();
        let all = serde_json::json!({ "id": "o1", "name": "Cáo", "folder": "C:/w", "look": 0,
            "state": "idle", "jobs": jobs, "chat": [] });
        serde_json::from_value(all).unwrap()
    }

    /// TC-NEWS-01: what is over is told, the window in front or not, with how much is left.
    #[test]
    fn parts_that_end_are_told_once_with_what_is_left() {
        let mut waiting = Waiting::default();
        let now = Instant::now();
        // Over before the app was opened: old news.
        assert_eq!(
            waiting.look(&[parts(&["done", "run", "run", "wait"])], now),
            []
        );
        let after = [parts(&["done", "done", "failed", "wait"])];
        let told = waiting.look(&after, now);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].title, "Cáo: 1 việc xong, 1 việc hỏng");
        assert_eq!(told[0].body, "Xong: Việc 1. Hỏng: Việc 2. Còn 1 việc.");
        assert!(told[0].in_front);
        assert_eq!(waiting.look(&after, now), []);
        let told = waiting.look(&[parts(&["done", "done", "failed", "done"])], now);
        assert_eq!(
            told[0].body,
            "Xong: Việc 3. Không còn việc nào chạy hay chờ."
        );
    }

    /// TC-NEWS-02: a question nobody answers is told a second time, and no more.
    #[test]
    fn a_question_left_for_two_minutes_is_told_again_once() {
        let mut waiting = Waiting::default();
        let (asking, start) = ([orchestra(&["a1"], &[])], Instant::now());
        assert!(!waiting.look(&asking, start)[0].in_front);
        assert_eq!(waiting.look(&asking, start + Duration::from_secs(100)), []);
        let told = waiting.look(&asking, start + Duration::from_secs(121));
        assert_eq!(told[0].title, "Cáo vẫn đang chờ bạn");
        assert!(told[0].in_front);
        assert_eq!(waiting.look(&asking, start + Duration::from_secs(600)), []);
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
