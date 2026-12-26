//! What each machine lacks to take work of a project. Only an awake one is asked; what it said is
//! kept for while it sleeps, and one never asked is taken for ready. A name two accounts have is used by neither.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::cloud::Fleet;

/// An answer this fresh is not asked for again: the plan is looked at on every choice.
const FRESH: Duration = Duration::from_mins(1);
const TWIN: &str = "hai tài khoản cùng có máy tên này";
const UNKNOWN: &str = "chưa kiểm được";

#[derive(Clone, Serialize, Deserialize)]
struct Known {
    /// The probe's word for what is missing; empty when nothing.
    missing: String,
    #[serde(skip)]
    at: Option<Instant>,
}

pub(super) struct Probes {
    file: PathBuf,
    /// By machine and repository.
    seen: Mutex<BTreeMap<String, Known>>,
}

/// The probe's word as the plan says it.
fn words(missing: &str, repo: &str) -> Option<String> {
    let said = match missing {
        "" => return None,
        "repo" => return Some(format!("chưa có kho {repo}")),
        "giao" => "chưa có cloud-giao",
        "old" => "cloud-giao còn bản cũ",
        "tools" => "thiếu lệnh cần để làm việc",
        "login" => "chưa đăng nhập Claude",
        "disk" => "đĩa còn dưới 1 GB",
        _ => UNKNOWN,
    };
    Some(said.to_owned())
}

impl Probes {
    pub(super) fn new(file: PathBuf) -> Self {
        let text = std::fs::read(&file).ok();
        let seen = text.and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            seen: Mutex::new(seen.unwrap_or_default()),
        }
    }

    fn seen(&self) -> MutexGuard<'_, BTreeMap<String, Known>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why each machine of `listing` cannot take work of `repo`; a ready one is not named.
    pub(super) async fn lacking(
        &self,
        fleet: &dyn Fleet,
        listing: &[Value],
        repo: &str,
    ) -> BTreeMap<String, String> {
        let mut lacking = BTreeMap::new();
        let mut asking = JoinSet::new();
        for entry in listing {
            let Some(machine) = entry["agent_id"].as_str() else {
                continue;
            };
            if entry["twin"] == true {
                lacking.insert(machine.to_owned(), TWIN.to_owned());
                continue;
            }
            let known = self.seen().get(&format!("{machine}/{repo}")).cloned();
            let awake = entry["received_at"].as_f64() > Some(0.0);
            let fresh = |known: &Known| known.at.is_some_and(|at| at.elapsed() < FRESH);
            match known {
                Some(known) if !awake || fresh(&known) => {
                    if let Some(why) = words(&known.missing, repo) {
                        lacking.insert(machine.to_owned(), why);
                    }
                }
                // Never seen: it is taken for ready, and woken when the work is given.
                _ if !awake => {}
                _ => {
                    // Stands until the machine answers.
                    lacking.insert(machine.to_owned(), UNKNOWN.to_owned());
                    let call = fleet.call("readyTask", json!([machine, repo]));
                    let machine = machine.to_owned();
                    asking.spawn(async move { (machine, call.await) });
                }
            }
        }
        let mut answered = false;
        while let Some(done) = asking.join_next().await {
            let Ok((machine, Ok(answer))) = done else {
                continue;
            };
            let Some(missing) = answer.as_str() else {
                continue;
            };
            match words(missing, repo) {
                Some(why) => lacking.insert(machine.clone(), why),
                None => lacking.remove(&machine),
            };
            let known = Known {
                missing: missing.to_owned(),
                at: Some(Instant::now()),
            };
            self.seen().insert(format!("{machine}/{repo}"), known);
            answered = true;
        }
        if answered {
            self.save();
        }
        lacking
    }

    fn save(&self) {
        let Ok(text) = serde_json::to_vec(&*self.seen()) else {
            return;
        };
        if std::fs::write(&self.file, text).is_err() {
            eprintln!("[Orchestra] what the machines lack was not saved");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::super::parts_tests::Fake;
    use super::super::tests::held;
    use super::*;

    fn file(name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("pa-ready-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        file
    }

    fn awake(name: &str) -> Value {
        json!({ "agent_id": name, "received_at": 9e15 })
    }

    fn asleep(name: &str) -> Value {
        json!({ "agent_id": name, "received_at": 0 })
    }

    fn said(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        let pairs = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        pairs.collect()
    }

    #[tokio::test]
    async fn an_awake_machine_is_asked_once_a_minute_and_says_what_it_lacks() {
        let fake = Arc::new(Fake::default());
        held(&fake.lacks).insert("danh3".to_owned(), Ok("repo".to_owned()));
        held(&fake.lacks).insert("danh5".to_owned(), Ok("disk".to_owned()));
        held(&fake.lacks).insert("danh6".to_owned(), Ok("login".to_owned()));
        let file = file("awake");
        let ready = Probes::new(file.clone());
        let listing = ["danh3", "danh4", "danh5", "danh6"].map(awake);
        let first = ready.lacking(&fake, &listing, "sporto").await;
        assert_eq!(
            first,
            said(&[
                ("danh3", "chưa có kho sporto"),
                ("danh5", "đĩa còn dưới 1 GB"),
                ("danh6", "chưa đăng nhập Claude")
            ])
        );
        assert_eq!(ready.lacking(&fake, &listing, "sporto").await, first);
        assert_eq!(fake.count("readyTask"), 4);
        // Another project is another question.
        ready.lacking(&fake, &listing, "khac").await;
        assert_eq!(fake.count("readyTask"), 8);
        std::fs::remove_file(file).unwrap();
    }

    #[tokio::test]
    async fn a_sleeping_machine_is_not_woken_and_keeps_what_it_said_over_a_restart() {
        let fake = Arc::new(Fake::default());
        held(&fake.lacks).insert("danh3".to_owned(), Ok("old".to_owned()));
        let file = file("asleep");
        let before = Probes::new(file.clone());
        before
            .lacking(&fake, &[awake("danh3"), awake("danh4")], "sporto")
            .await;
        let after = Probes::new(file.clone());
        let listing = [asleep("danh3"), asleep("danh4"), asleep("danh6")];
        // One never seen may still take work: it is woken when the work is given.
        assert_eq!(
            after.lacking(&fake, &listing, "sporto").await,
            said(&[("danh3", "cloud-giao còn bản cũ")])
        );
        assert_eq!(fake.count("readyTask"), 2);
        std::fs::remove_file(file).unwrap();
    }

    #[tokio::test]
    async fn a_twin_name_is_never_asked_and_a_silent_answer_is_not_kept() {
        let fake = Arc::new(Fake::default());
        held(&fake.lacks).insert("danh4".to_owned(), Err("timeout".to_owned()));
        let file = file("twin");
        let ready = Probes::new(file.clone());
        let mut twin = awake("danh");
        twin["twin"] = json!(true);
        let listing = [twin, awake("danh4")];
        assert_eq!(
            ready.lacking(&fake, &listing, "sporto").await,
            said(&[
                ("danh", "hai tài khoản cùng có máy tên này"),
                ("danh4", "chưa kiểm được")
            ])
        );
        held(&fake.lacks).remove("danh4");
        assert!(
            !ready
                .lacking(&fake, &listing, "sporto")
                .await
                .contains_key("danh4")
        );
        assert_eq!(fake.count("readyTask"), 2);
        let _ = std::fs::remove_file(file);
    }
}
