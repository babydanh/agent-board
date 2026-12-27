use std::path::Path;
use std::sync::Arc;

use pa_orchestra::contract::routine::{Ended, Wakes};
use pa_orchestra::service::{Config, Service};
use serde_json::json;

use super::{Add, HOUR, Routines};
use crate::orchestra::feature::Context;

/// A project of the head conductor, and no program: asking a model fails at once.
async fn lab() -> (std::path::PathBuf, Arc<Routines>) {
    let id = pa_os::system::random_uuid().unwrap();
    let root = std::env::temp_dir().join(format!("pa-routines-{id}"));
    std::fs::create_dir_all(root.join("project/.git/logs")).unwrap();
    std::fs::write(root.join("project/.git/logs/HEAD"), "1\n").unwrap();
    let file = root.join("orchestra.json");
    let project = json!({ "id": "o1", "name": "Cáo", "folder": root.join("project"), "look": 0,
        "session": null, "next": 1, "jobs": [], "chat": [] });
    std::fs::write(
        &file,
        json!({ "next": 2, "orchestras": [project] }).to_string(),
    )
    .unwrap();
    let service = Service::start(Config {
        file,
        claude: "no-such-program".into(),
        extra_args: Vec::new(),
        idle: std::time::Duration::from_mins(1),
        omp: None,
        sessions: None,
    });
    let service = service.await.unwrap();
    service.keep_head(root.join("head")).await.unwrap();
    let context = Context {
        config: crate::orchestra::Config::new(root.clone(), root.clone()),
        service,
    };
    (root, Arc::new(Routines::new(&Arc::new(context))))
}

fn add(on: Wakes, script: &str) -> Add {
    Add {
        owner: "o1".to_owned(),
        name: "Canh lỗi".to_owned(),
        on,
        script: script.to_owned(),
        words: "Sửa lỗi vừa thấy".to_owned(),
    }
}

/// As if it had run once by hand with a clean result.
fn let_alone(routines: &Arc<Routines>, id: &str) {
    routines.change(id, |kept| kept.routine.proven = true);
    routines.set_alone(id, true).unwrap();
}

fn asked_a_model(routines: &Routines) -> bool {
    let all = routines.context.service.orchestras();
    all.iter().any(|one| one.name == "Canh lỗi")
}

async fn end(root: &Path, routines: &Routines) {
    routines.context.service.shutdown().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// 4.6: the script of every hour finds nothing.
#[tokio::test]
async fn a_day_without_events_asks_no_model() {
    let (root, routines) = lab().await;
    let hourly = routines.add(add(Wakes::Hour, "exit 0")).unwrap();
    let commits = routines.add(add(Wakes::Commit, "echo x")).unwrap();
    let_alone(&routines, &hourly);
    let_alone(&routines, &commits);
    let mut runs = 0;
    for minute in 1..=24 * 60 {
        let now = 10 * HOUR + minute * 60_000;
        for id in routines.due(now) {
            assert_eq!(id, hourly);
            routines.go(&id, false, now).await;
            runs += 1;
        }
    }
    assert_eq!(runs, 24, "at most once an hour");
    let last = routines.list().routines[0].last.clone().unwrap();
    assert_eq!(last.ended, Ended::Quiet, "{last:?}");
    assert!(!asked_a_model(&routines));
    end(&root, &routines).await;
}

#[tokio::test]
async fn a_commit_wakes_one_and_what_it_finds_goes_to_a_model() {
    let (root, routines) = lab().await;
    let id = routines.add(add(Wakes::Commit, "echo hong")).unwrap();
    let_alone(&routines, &id);
    let now = 10 * HOUR;
    assert_eq!(routines.due(now).len(), 0);
    std::fs::write(root.join("project/.git/logs/HEAD"), "1\n2\n").unwrap();
    assert_eq!(routines.due(now), std::slice::from_ref(&id));
    routines.go(&id, false, now).await;
    assert!(asked_a_model(&routines));
    // There is no program, so the run failed: it does not go on alone.
    let one = routines.list().routines.remove(0);
    assert_eq!(one.last.unwrap().ended, Ended::Failed);
    assert!(!one.alone && !one.proven);
    // Its own commits do not wake it.
    let_alone(&routines, &id);
    assert_eq!(routines.due(now + HOUR).len(), 0);
    end(&root, &routines).await;
}

/// 4.7, and a script that breaks costs no model call.
#[tokio::test]
async fn only_a_clean_run_by_hand_lets_one_run_alone() {
    let (root, routines) = lab().await;
    let id = routines.add(add(Wakes::Hour, "exit 3")).unwrap();
    assert!(routines.set_alone(&id, true).is_err());
    routines.go(&id, true, HOUR).await;
    assert!(routines.set_alone(&id, true).is_err());
    assert!(!asked_a_model(&routines));
    // What was saved is there after a restart.
    let again = Routines::new(&routines.context);
    assert_eq!(again.list(), routines.list());
    assert_eq!(again.list().routines[0].last.as_ref().unwrap().at, HOUR);
    end(&root, &routines).await;
}
