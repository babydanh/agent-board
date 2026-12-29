use std::path::Path;
use std::time::Duration;

use pa_orchestra::contract::share::ShareState;

use super::links::{Links, Refused, Server};
use super::view::shown;

fn server() -> Server {
    Server {
        port: 1,
        task: tokio::spawn(std::future::pending()),
    }
}

fn add(links: &Links, conductor: &str, lasts: Duration) -> Result<(), String> {
    let listen = || Ok(server());
    let expire = |_| tokio::spawn(std::future::pending::<()>()).abort_handle();
    links.add(conductor, lasts, listen, expire)
}

fn token(links: &Links, conductor: &str) -> String {
    let url = links.state_of(conductor).url.unwrap_or_default();
    url.split_once("token=")
        .map_or_else(String::new, |(_, t)| t.to_owned())
}

#[tokio::test]
async fn a_link_past_its_time_lets_nobody_in() {
    let links = Links::default();
    assert_eq!(add(&links, "o1", Duration::ZERO), Ok(()));
    let refused = links.enter(&token(&links, "o1")).err();
    assert_eq!(refused, Some(Refused::Unknown));
}

#[tokio::test]
async fn a_new_link_replaces_the_old_one_and_twenty_is_the_most() {
    let links = Links::default();
    let minute = Duration::from_mins(1);
    assert_eq!(add(&links, "o1", minute), Ok(()));
    let old = token(&links, "o1");
    assert_eq!(add(&links, "o1", minute), Ok(()));
    assert_eq!(links.enter(&old).err(), Some(Refused::Unknown));
    for n in 2..=20 {
        assert_eq!(add(&links, &format!("o{n}"), minute), Ok(()), "{n}");
    }
    assert!(add(&links, "o21", minute).is_err());
    links.close().await;
    assert_eq!(links.state_of("o1").state, ShareState::Off);
    assert!(
        add(&links, "o1", minute).is_err(),
        "nothing opens after the end"
    );
}

fn sample() -> pa_orchestra::wire::Orchestra {
    let sample = include_str!("../../../../../../contract/orchestra/server-messages.json");
    let messages: serde_json::Value = serde_json::from_str(sample).unwrap_or_default();
    let orchestra = messages[0]["orchestras"][0].clone();
    let orchestra = serde_json::from_value::<pa_orchestra::wire::Orchestra>(orchestra);
    let Ok(orchestra) = orchestra else {
        panic!("the sample has an orchestra");
    };
    orchestra
}

/// A helper's command is in its job's last lines before anybody is asked about it.
#[test]
fn the_last_lines_of_a_job_stay_with_the_owner() {
    let mut orchestra = sample();
    orchestra.jobs[0].tail = vec!["Bash curl https://inner.test".to_owned()];
    let seen = shown(orchestra, Path::new("C:/Users/An"));
    assert!(seen.jobs.iter().all(|job| job.tail.is_empty()));
}

/// Why a job failed is the raw word of a program, and may hold a path, an address or a key.
#[test]
fn why_a_job_failed_and_where_it_ran_stay_with_the_owner() {
    let mut orchestra = sample();
    orchestra.jobs[0].error = Some("C:/Users/An/.env: KEY=abc".to_owned());
    orchestra.jobs[0].machine = Some("danh".to_owned());
    let seen = shown(orchestra, Path::new("C:/Users/An"));
    assert_eq!((&seen.jobs[0].error, &seen.jobs[0].machine), (&None, &None));
}

/// Every field is named here: a new one does not compile until it is decided whether a viewer
/// may read it.
#[test]
#[expect(clippy::too_many_lines, reason = "one line for each field")]
fn a_viewer_reads_only_what_was_chosen_for_them() {
    let mut orchestra = sample();
    orchestra.mode = Some("cloud".to_owned());
    orchestra.screen = true;
    orchestra.knows = Some("sửa C:/Users/An/.env".to_owned());
    orchestra.steps = vec![pa_orchestra::wire::LogLine {
        seq: 1,
        at: 1,
        kind: pa_orchestra::wire::LogKind::Tool,
        text: "cat C:/Users/An/.env".to_owned(),
        trace: None,
    }];
    orchestra.apps = vec![pa_orchestra::wire::App {
        name: "Web".to_owned(),
        folder: "C:/Users/An/web".to_owned(),
    }];
    orchestra.jobs[0].task = Some("fix C:/Users/An/.env".to_owned());
    orchestra.jobs[0].consent = Some("cloud/danh-secret".to_owned());
    orchestra.jobs[0].report = Some("khoá ở C:/Users/An/.env".to_owned());
    orchestra.jobs[0].proofs = vec![pa_orchestra::wire::Proof {
        text: Some("khoá ở C:/Users/An/.env".to_owned()),
        ..Default::default()
    }];
    orchestra.jobs[0].steps = vec![pa_orchestra::wire::Step {
        text: "đọc C:/Users/An/.env".to_owned(),
        state: pa_orchestra::wire::JobState::Run,
    }];
    // It names another project.
    orchestra.jobs[0].waits = Some("máy đang chạy việc nặng của Salesbot".to_owned());
    orchestra.rules = Some("đừng đụng C:/Users/An/.env".to_owned());
    orchestra.habit = Some(pa_orchestra::wire::Habit {
        name: "khoa".to_owned(),
        when: "đọc khoá".to_owned(),
        always: true,
        text: "khoá ở C:/Users/An/.env".to_owned(),
    });
    let seen = shown(orchestra, Path::new("C:/Users/An"));
    let pa_orchestra::wire::Orchestra {
        id: _,
        name: _,
        folder: _,
        look: _,
        role: _,
        parent: _,
        apps,
        state: _,
        error: _,
        engine: _,
        account,
        machine,
        mode,
        model: _,
        asleep: _,
        queued: _,
        tools: _,
        ask: _,
        plan,
        habit,
        jobs,
        chat: _,
        steps,
        talk,
        context: _,
        rules,
        screen,
        knows,
    } = seen;
    assert_eq!(knows.as_deref(), Some("sửa ~/.env"));
    assert!(!screen);
    assert_eq!((rules, habit), (None, None));
    assert_eq!((account, machine, mode, plan), (None, None, None, None));
    assert_eq!(talk, []);
    assert_eq!(steps, []);
    assert_eq!(apps, []);
    for job in jobs {
        let pa_orchestra::wire::Job {
            to: _,
            id: _,
            title: _,
            after: _,
            state: _,
            tail,
            ask: _,
            started_at: _,
            ended_at: _,
            folder,
            branch: _,
            error,
            machine,
            reason,
            consent,
            task,
            model: _,
            report,
            proofs,
            changes: _,
            steps,
            waits,
        } = job;
        assert_eq!((steps, waits), (Vec::new(), None));
        assert_eq!(report, None);
        assert_eq!(proofs, []);
        assert_eq!(tail, Vec::<String>::new());
        assert_eq!((folder, error, machine, reason), (None, None, None, None));
        assert_eq!((consent, task), (None, None));
    }
}

/// What a viewer reads of `text`, said about the project in `folder` by the user of `home`.
fn seen(home: &str, folder: &str, text: &str) -> String {
    let mut orchestra = sample();
    folder.clone_into(&mut orchestra.folder);
    text.clone_into(&mut orchestra.jobs[0].title);
    shown(orchestra, Path::new(home)).jobs[0].title.clone()
}

#[test]
fn a_path_shows_neither_the_users_name_nor_where_the_project_is() {
    let (home, project) = (r"C:\Users\An Bình", "C:/Users/An Bình/work/shop");
    for (text, shown) in [
        (
            r"[C:\Users\An Bình\.pixel-agents\attachments\a.png]",
            r"[~\.pixel-agents\attachments\a.png]",
        ),
        ("sửa c:/users/AN BÌNH/work/shop/a.rs", "sửa shop/a.rs"),
        (r"C:\Users\An Bình\Work\Shop, xong", "shop, xong"),
        (r#""C:\\Users\\An Bình\\x""#, r#""~\\x""#),
        ("cd /c/Users/An Bình/x", "cd ~/x"),
        ("C:/Users/An Bình", "~"),
        ("C:/Users/An Bình2/x", "C:/Users/An Bình2/x"),
        ("D:/khác/x", "D:/khác/x"),
    ] {
        assert_eq!(seen(home, project, text), shown, "{text}");
    }
    let unix = seen("/home/an", "/srv/shop", "/srv/shop/a /home/an/b");
    assert_eq!(unix, "shop/a ~/b");
}

#[test]
fn the_name_stays_hidden_when_the_project_is_or_holds_the_home() {
    let home = "C:/Users/An";
    assert_eq!(seen(home, home, "C:/Users/An/x"), "~/x");
    assert_eq!(
        seen(home, "C:/Users", "C:/Users/An/x C:/Users/y"),
        "~/x Users/y"
    );
    let mut orchestra = sample();
    home.clone_into(&mut orchestra.folder);
    assert_eq!(shown(orchestra, Path::new(home)).folder, "~");
}

#[test]
fn the_plan_the_messages_and_the_way_to_a_machine_stay_with_the_owner() {
    let mut orchestra = sample();
    orchestra.plan = Some(pa_orchestra::wire::Plan {
        plan_id: "p1".to_owned(),
        goal: String::new(),
        parts: Vec::new(),
    });
    orchestra.talk.push(pa_orchestra::wire::Talk {
        from: "a".to_owned(),
        to: "b".to_owned(),
        text: "KEY=abc".to_owned(),
        at: 0,
        delivered: false,
    });
    orchestra.jobs[0].machine = Some("danh3".to_owned());
    orchestra.jobs[0].reason = Some("C:/Users/An/.env: KEY=abc".to_owned());
    orchestra.jobs[0].branch = Some("cloud/danh3-x".to_owned());
    let seen = shown(orchestra, Path::new("C:/Users/An"));
    assert_eq!((seen.plan, seen.talk.len()), (None, 0));
    assert_eq!((&seen.jobs[0].reason, &seen.jobs[0].branch), (&None, &None));
}

#[test]
fn a_part_brought_home_still_hides_the_branch_named_after_its_machine() {
    let mut orchestra = sample();
    orchestra.jobs[0].machine = None;
    orchestra.jobs[0].branch = Some("cloud/danh3-x".to_owned());
    let seen = shown(orchestra, Path::new("C:/Users/An"));
    assert_eq!(seen.jobs[0].branch, None);
}
