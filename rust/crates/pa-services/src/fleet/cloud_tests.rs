//! Unit tests of the cloud control's terminal bookkeeping (`openTerminal`).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use super::{CloudControl, FleetError, Opened, TerminalPort, futures_lite, lock};
use crate::fleet::instabox::Launcher;

/// A terminal slice that records what it is asked; its announce fails while `refuse` holds.
#[derive(Default)]
struct FakePort {
    refuse: Mutex<bool>,
    live: Mutex<Vec<u64>>,
    serials: Mutex<u64>,
    disposed: Mutex<Vec<Opened>>,
}

impl TerminalPort for FakePort {
    fn has(&self, id: u64) -> futures_lite::BoxedHas {
        let live = lock(&self.live).contains(&id);
        Box::pin(async move { live })
    }

    fn open(
        &self,
        id: u64,
        _file: String,
        _argv: Vec<String>,
        _cwd: PathBuf,
        _env: BTreeMap<String, String>,
    ) -> futures_lite::BoxedOpen {
        lock(&self.live).push(id);
        let serial = {
            let mut serials = lock(&self.serials);
            *serials += 1;
            format!("r{serials}")
        };
        Box::pin(async move {
            Ok(Opened {
                id,
                serial,
                pid: json!(7),
            })
        })
    }

    fn announce(&self, _opened: &Opened) -> futures_lite::BoxedAnnounce {
        let refused = *lock(&self.refuse);
        Box::pin(async move {
            if refused {
                Err(FleetError::Other("connection closed".to_owned()))
            } else {
                Ok(())
            }
        })
    }

    fn dispose(&self, opened: &Opened) -> pa_rpc::BoxFuture<()> {
        lock(&self.live).retain(|id| *id != opened.id);
        lock(&self.disposed).push(opened.clone());
        Box::pin(async {})
    }
}

/// A cloud control whose `danh1` account is known; its `InstaBox` never starts (no real CLI).
fn cloud() -> CloudControl {
    let home = std::env::temp_dir();
    let cloud = CloudControl::new(
        home.clone(),
        Launcher {
            file: "pa-fleet-test-no-instabox".to_owned(),
            args: Vec::new(),
        },
    );
    *lock(&cloud.accounts) = Some((Instant::now(), HashMap::from([("danh1".to_owned(), home)])));
    cloud
}

/// A cloud control over a CLI that logs each command and takes a while to list one machine.
fn slow_cloud(name: &str) -> (CloudControl, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pa-fleet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let (script, calls) = (dir.join("cli.cjs"), dir.join("calls.txt"));
    std::fs::write(
        &script,
        "const [log, command] = process.argv.slice(2);\n\
         require('node:fs').appendFileSync(log, command + '\\n');\n\
         const machines = [{ name: 'danh1', state: 'running' }];\n\
         setTimeout(() => { if (command === 'ls') console.log(JSON.stringify(machines)); }, 300);\n",
    )
    .expect("script");
    let launcher = Launcher {
        file: "node".to_owned(),
        args: [&script, &calls]
            .map(|path| path.to_string_lossy().into_owned())
            .to_vec(),
    };
    (CloudControl::new(dir.clone(), launcher), dir, calls)
}

fn listings(calls: &std::path::Path) -> usize {
    let log = std::fs::read_to_string(calls).expect("calls");
    log.lines().filter(|line| *line == "ls").count()
}

/// TC-RAM-CLOUD-01: the board asks for several machines at once; each used to list every account.
#[tokio::test]
async fn callers_at_the_same_time_should_share_one_account_listing() {
    let (cloud, dir, calls) = slow_cloud("accounts");
    let (a, b, c) = tokio::join!(
        cloud.account_for("danh1"),
        cloud.account_for("danh1"),
        cloud.account_for("danh1")
    );
    let count = listings(&calls);
    let _ = std::fs::remove_dir_all(&dir);
    let home = dir.join(".config");
    assert_eq!((a, b, c), (Ok(home.clone()), Ok(home.clone()), Ok(home)));
    assert_eq!(count, 1);
}

/// A machine the cached listing lacks may be new: each later question lists again, as Node does.
#[tokio::test]
async fn an_unknown_machine_should_be_looked_for_again_each_time() {
    let (cloud, dir, calls) = slow_cloud("unknown");
    assert!(cloud.account_for("danh9").await.is_err());
    assert!(cloud.account_for("danh9").await.is_err());
    let count = listings(&calls);
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(count, 2);
}

/// TC-RAM-CLOUD-02
#[tokio::test]
async fn callers_at_the_same_time_should_share_one_running_tmux_read() {
    let (cloud, dir, calls) = slow_cloud("tmux");
    let (a, b) = tokio::join!(cloud.read_running_tmux(), cloud.read_running_tmux());
    let count = listings(&calls);
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(a, b);
    assert_eq!(count, 1);
}

#[tokio::test]
async fn a_terminal_node_never_heard_of_is_disposed_and_its_id_forgotten() {
    let cloud = cloud();
    let port = FakePort::default();
    *lock(&port.refuse) = true;
    let failed = cloud.open_terminal(&port, "danh1", "work").await;
    assert!(failed.is_err(), "{failed:?}");
    let disposed = lock(&port.disposed).clone();
    assert_eq!(disposed.len(), 1, "{disposed:?}");
    assert!(lock(&cloud.terminal_ids).get("danh1/work").is_none());

    // The next open spawns again under an id Node will hear about.
    *lock(&port.refuse) = false;
    let id = cloud
        .open_terminal(&port, "danh1", "work")
        .await
        .expect("opened");
    assert_eq!(lock(&port.live).clone(), vec![id]);
    assert_ne!(id, disposed[0].id);
}

#[cfg(unix)]
#[test]
fn a_stopped_task_is_marked_so_nothing_wakes_it_again() {
    let home = std::env::temp_dir().join(format!("pa-stop-{}", std::process::id()));
    std::fs::create_dir_all(home.join(".cloud-viec")).unwrap();
    let record = home.join(".cloud-viec/pa-no-such-session.json");
    std::fs::write(&record, "{\n  \"status\": \"dang-lam\"\n}").unwrap();
    let ran = std::process::Command::new("sh")
        .args(["-c", &super::stop_script("pa-no-such-session")])
        .env("HOME", &home)
        .status()
        .unwrap();
    let left = std::fs::read_to_string(&record).unwrap();
    std::fs::remove_dir_all(home).unwrap();
    assert!(ran.success());
    assert!(left.contains("\"status\": \"dung\""), "{left}");
}

/// The model chosen in the plan goes on the line that starts the work; none chosen says nothing.
#[tokio::test]
async fn a_task_starts_with_the_chosen_model_and_none_adds_nothing() {
    let dir = std::env::temp_dir().join(format!("pa-fleet-model-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let (script, calls) = (dir.join("cli.cjs"), dir.join("calls.txt"));
    std::fs::write(
        &script,
        "const [log, ...args] = process.argv.slice(2);\n\
         require('node:fs').appendFileSync(log, args.join(' ') + '\\n');\n\
         if (args[0] === 'ls') console.log(JSON.stringify([{ name: 'danh1', state: 'running' }]));\n\
         else console.log('OK viec /data/home/wt/viec cloud/danh1-viec');\n",
    )
    .expect("script");
    let launcher = Launcher {
        file: "node".to_owned(),
        args: [&script, &calls]
            .map(|path| path.to_string_lossy().into_owned())
            .to_vec(),
    };
    let cloud = CloudControl::new(dir.clone(), launcher);
    let (repo, engine) = (json!("web"), json!("claude"));
    for model in [json!("haiku"), json!(null)] {
        let sent = cloud
            .create_task("danh1", &repo, "viec", "làm", &engine, &model, &Value::Null)
            .await;
        assert!(sent.is_ok(), "{sent:?}");
    }
    let bad = json!("--dangerous");
    assert!(
        cloud
            .create_task("danh1", &repo, "viec", "làm", &engine, &bad, &Value::Null)
            .await
            .is_err()
    );
    let log = std::fs::read_to_string(&calls).expect("calls");
    let _ = std::fs::remove_dir_all(&dir);
    let started: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("cloud-giao"))
        .collect();
    assert_eq!(started.len(), 2, "{log}");
    assert!(
        started[0].contains("cloud-giao --model haiku web viec danh1"),
        "{log}"
    );
    assert!(started[1].contains("cloud-giao web viec danh1"), "{log}");
}

/// Two accounts may each have a machine of one name: which one a task would reach is a guess.
#[tokio::test]
async fn a_name_two_accounts_have_is_marked_as_a_twin() {
    let (cloud, dir, _calls) = slow_cloud("twin");
    std::fs::create_dir_all(dir.join(".config-instabox/second")).expect("second account");
    let listing = cloud.read_running_tmux().await.expect("listing");
    let _ = std::fs::remove_dir_all(dir);
    let machines = listing["machines"].as_array().expect("machines");
    assert_eq!(machines.len(), 1, "{listing}");
    assert_eq!(machines[0]["twin"], json!(true), "{listing}");
}

/// What the probe says on a machine laid out in a temporary folder.
#[cfg(unix)]
fn probe(giao: Option<&str>, repo: bool, min_free_kb: &str) -> String {
    probe_signed(giao, repo, min_free_kb, true)
}

#[cfg(unix)]
fn probe_signed(giao: Option<&str>, repo: bool, min_free_kb: &str, signed_in: bool) -> String {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    static EACH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = EACH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pa-ready-{}-{n}", std::process::id()));
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    if repo {
        std::fs::create_dir_all(dir.join("sporto/.git")).expect("repo");
    }
    if let Some(body) = giao {
        let file = bin.join("cloud-giao");
        std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).expect("cloud-giao");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let claude = bin.join("claude");
    let code = i32::from(!signed_in);
    std::fs::write(&claude, format!("#!/bin/sh\nexit {code}\n")).expect("claude");
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let mut child = std::process::Command::new("bash")
        .args(["-s", "--", "sporto"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("CLOUD_ROOT", &dir)
        .env("CLOUD_MIN_FREE_KB", min_free_kb)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("bash");
    let script = crate::fleet::scripts::TASK_READY_SCRIPT;
    let mut input = child.stdin.take().expect("stdin");
    input.write_all(script.as_bytes()).expect("script");
    drop(input);
    let out = child.wait_with_output().expect("probe");
    std::fs::remove_dir_all(dir).expect("cleanup");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[cfg(unix)]
#[test]
fn a_machine_says_what_it_lacks_for_a_project() {
    const GOOD: &str = "# --check --tail --don\nexit 0";
    assert_eq!(probe(Some(GOOD), true, "0"), "READY");
    assert_eq!(probe(None, true, "0"), "MISS giao");
    assert_eq!(probe(Some("# --check\nexit 0"), true, "0"), "MISS old");
    // One that cannot tidy would leave every task on the machine.
    assert_eq!(
        probe(Some("# --check --tail\nexit 0"), true, "0"),
        "MISS old"
    );
    assert_eq!(
        probe(Some("# --check --tail --don\nexit 6"), true, "0"),
        "MISS tools"
    );
    assert_eq!(probe(Some(GOOD), false, "0"), "MISS repo");
    assert_eq!(probe(Some(GOOD), true, "999999999999"), "MISS disk");
    assert_eq!(probe_signed(Some(GOOD), true, "0", false), "MISS login");
}

/// A worker's session: the number is the app's, and a return opens the same one.
#[tokio::test]
async fn a_task_of_a_worker_names_its_session() {
    let dir = std::env::temp_dir().join(format!("pa-fleet-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let (script, calls) = (dir.join("cli.cjs"), dir.join("calls.txt"));
    std::fs::write(
        &script,
        "const [log, ...args] = process.argv.slice(2);\n\
         require('node:fs').appendFileSync(log, args.join(' ') + '\\n');\n\
         if (args[0] === 'ls') console.log(JSON.stringify([{ name: 'danh1', state: 'running' }]));\n\
         else if (args.includes('old')) { console.log('Repo phai la backend'); process.exit(2); }\n\
         else console.log('OK done');\n",
    )
    .expect("script");
    let launcher = Launcher {
        file: "node".to_owned(),
        args: [&script, &calls]
            .map(|path| path.to_string_lossy().into_owned())
            .to_vec(),
    };
    let cloud = CloudControl::new(dir.clone(), launcher);
    let id = "0f0f0f0f-1111-2222-3333-444444444444";
    let (repo, none) = (json!("sporto"), Value::Null);
    let give = async |slug: &str, session: Value| {
        cloud
            .create_task("danh1", &repo, slug, "làm", &none, &none, &session)
            .await
    };
    let new = give("new", json!({ "id": id, "resume": false })).await;
    let back = give("back", json!({ "id": id, "resume": true })).await;
    let old = give("old", json!({ "id": id, "resume": true })).await;
    let bad = give("bad", json!({ "id": "--x", "resume": true })).await;
    let log = std::fs::read_to_string(&calls).expect("calls");
    let _ = std::fs::remove_dir_all(dir);
    assert!(new.is_ok() && back.is_ok(), "{new:?} {back:?}");
    assert!(
        log.contains(&format!("cloud-giao --session {id} sporto new danh1")),
        "{log}"
    );
    assert!(
        log.contains(&format!("cloud-giao --resume {id} sporto back danh1")),
        "{log}"
    );
    let old = format!("{:?}", old.expect_err("an old cloud-giao"));
    assert!(old.contains("bản cũ"), "{old}");
    assert!(bad.is_err() && !log.contains("--x"), "{log}");
}

/// What `doneTask` sends, and how each answer of the machine reads.
#[tokio::test]
async fn a_done_task_is_cleaned_with_the_merged_commit_and_a_refusal_is_told() {
    let dir = std::env::temp_dir().join(format!("pa-fleet-done-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let (script, calls) = (dir.join("cli.cjs"), dir.join("calls.txt"));
    std::fs::write(
        &script,
        "const [log, ...args] = process.argv.slice(2);\n\
         require('node:fs').appendFileSync(log, args.join(' ') + '\\n');\n\
         if (args[0] === 'ls') console.log(JSON.stringify([{ name: 'danh1', state: 'running' }]));\n\
         else if (args.includes('orch-kept')) { console.log('KB 12\\nGIU con file chua commit'); process.exit(7); }\n\
         else if (args.includes('orch-old')) { console.log('Repo phai la backend'); process.exit(2); }\n\
         else if (args.includes('--don')) console.log('KB 40\\nOK done');\n",
    )
    .expect("script");
    let launcher = Launcher {
        file: "node".to_owned(),
        args: [&script, &calls]
            .map(|path| path.to_string_lossy().into_owned())
            .to_vec(),
    };
    let cloud = CloudControl::new(dir.clone(), launcher);
    let sha = "a".repeat(40);
    let cleaned = cloud.done_task("danh1", "orch-ok", &sha).await;
    let kept = cloud.done_task("danh1", "orch-kept", &sha).await;
    let old = cloud.done_task("danh1", "orch-old", "").await;
    let other = cloud.done_task("danh1", "site-filter", &sha).await;
    let not_a_sha = cloud.done_task("danh1", "orch-ok", "main").await;
    let log = std::fs::read_to_string(&calls).expect("calls");
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(cleaned, Ok((true, String::new(), 40)));
    assert_eq!(kept, Ok((false, "con file chua commit".to_owned(), 12)));
    assert_eq!(old, Ok((false, "cloud-giao còn bản cũ".to_owned(), 0)));
    assert!(other.is_err() && not_a_sha.is_err());
    assert!(
        log.contains(&format!("-- cloud-giao --don orch-ok {sha}\n")),
        "{log}"
    );
    assert!(log.contains("-- cloud-giao --don orch-old\n"), "{log}");
    assert!(!log.contains("site-filter"), "{log}");
}

/// A machine that is dozing off is still listed as running but answers nothing: it stays in the
/// list, as one that sleeps.
#[tokio::test]
async fn a_machine_that_does_not_answer_is_listed_asleep_not_dropped() {
    let (cloud, dir, _calls) = slow_cloud("dozing");
    std::fs::write(
        dir.join("cli.cjs"),
        "const [, command] = process.argv.slice(2);\n\
         if (command === 'ls') console.log(JSON.stringify([{ name: 'danh1', state: 'running' }]));\n\
         else process.exit(1);\n",
    )
    .expect("script");
    let listing = cloud.read_running_tmux().await.expect("listing");
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(
        listing["machines"][0]["agent_id"],
        json!("danh1"),
        "{listing}"
    );
    assert_eq!(listing["machines"][0]["received_at"], json!(0), "{listing}");
}

/// `tmux` answers with an error on a machine with no session at all; that machine is awake.
#[cfg(unix)]
#[test]
fn a_machine_with_no_session_answers_the_list_as_awake() {
    let dir = std::env::temp_dir().join(format!("pa-panes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let out = std::process::Command::new("sh")
        .args(["-c", super::super::scripts::TMUX_PANES_SCRIPT])
        .env("TMUX_TMPDIR", &dir)
        .env_remove("TMUX")
        .output()
        .expect("shell");
    let _ = std::fs::remove_dir_all(dir);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
}

/// The counts come on a line of their own before the text; an older machine sends none.
#[tokio::test]
async fn a_tail_carries_what_the_machine_counted() {
    let dir = std::env::temp_dir().join(format!("pa-fleet-tail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let script = dir.join("cli.cjs");
    std::fs::write(
        &script,
        "const args = process.argv.slice(2);\n\
         if (args[0] === 'ls') console.log(JSON.stringify([{ name: 'danh1', state: 'running' }]));\n\
         else if (args.includes('new')) process.stdout.write('FROM 6 xong\\nDEM 12 3 2\\nhai\\n');\n\
         else process.stdout.write('FROM 6 xong\\nhai\\n');\n",
    )
    .expect("script");
    let launcher = Launcher {
        file: "node".to_owned(),
        args: vec![script.to_string_lossy().into_owned()],
    };
    let cloud = CloudControl::new(dir.clone(), launcher);
    let new = cloud.tail_task("danh1", "new", 0).await.expect("tail");
    assert_eq!(
        (new.changes, new.text.as_str()),
        (Some([12, 3, 2]), "hai\n")
    );
    let old = cloud.tail_task("danh1", "old", 0).await.expect("tail");
    assert_eq!((old.changes, old.text.as_str()), (None, "hai\n"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A pretended machine whose home is a temporary folder: `exec` runs the command right there. With
/// `work`, the record of the task `viec` names that folder of it.
#[cfg(unix)]
fn machine_at_home(name: &str, work: Option<&str>) -> (CloudControl, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pa-fleet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".cloud-viec")).expect("temp dir");
    if let Some(work) = work {
        // As cloud-giao writes it.
        let record = json!({ "slug": "viec", "cwd": dir.join(work), "kind": "web" });
        let record = serde_json::to_string_pretty(&record).expect("json");
        std::fs::write(dir.join(".cloud-viec/viec.json"), record).expect("record");
    }
    let script = dir.join("cli.cjs");
    std::fs::write(
        &script,
        "const [home, command, ...args] = process.argv.slice(2);\n\
         if (command === 'ls') console.log(JSON.stringify([{ name: 'danh1', state: 'running' }]));\n\
         if (command === 'exec') {\n\
           const [file, ...rest] = args.slice(args.indexOf('--') + 1);\n\
           const env = { ...process.env, HOME: home };\n\
           const { status } = require('child_process').spawnSync(file, rest, { stdio: 'inherit', env });\n\
           process.exit(status);\n\
         }\n",
    )
    .expect("script");
    let launcher = Launcher {
        file: "node".to_owned(),
        args: [&script, &dir]
            .map(|path| path.to_string_lossy().into_owned())
            .to_vec(),
    };
    (CloudControl::new(dir.clone(), launcher), dir)
}

#[cfg(unix)]
#[tokio::test]
async fn a_shell_of_a_task_is_started_over_ssh_in_its_worktree() {
    let (cloud, dir) = machine_at_home("shell", Some("it's work"));
    std::fs::create_dir_all(dir.join("it's work")).expect("worktree");
    let shell = cloud.task_shell("danh1", "viec").await.expect("a shell");
    assert_eq!(shell["file"], "node");
    assert_eq!(shell["env"]["TERM"], "xterm-256color");
    assert_eq!(shell["env"]["XDG_CONFIG_HOME"], json!(dir.join(".config")));
    let args: Vec<&str> = shell["args"]
        .as_array()
        .expect("args")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // After the script and its folder, which stand for the CLI.
    assert_eq!(args[2..6], ["ssh", "danh1", "--", "-tt"]);
    // ssh joins the rest with spaces for the shell of the machine.
    let login = dir.join("login");
    std::fs::write(&login, "#!/bin/sh\npwd\n").expect("login");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&login, mode).expect("mode");
    let ran = std::process::Command::new("sh")
        .args(["-c", &args[6..].join(" ")])
        .env("SHELL", &login)
        .output()
        .expect("sh");
    let _ = std::fs::remove_dir_all(&dir);
    let printed = String::from_utf8_lossy(&ran.stdout);
    assert!(printed.trim().ends_with("/it's work"), "{ran:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_task_whose_worktree_is_gone_from_its_machine_gets_no_shell() {
    for (name, work) in [("shell-gone", Some("gone")), ("shell-unknown", None)] {
        let (cloud, dir) = machine_at_home(name, work);
        let refused = cloud.task_shell("danh1", "viec").await;
        let _ = std::fs::remove_dir_all(dir);
        let why = "Worktree của việc này không còn trên máy đó";
        assert_eq!(refused, Err(FleetError::failed(why)));
    }
}

#[tokio::test]
async fn no_shell_is_asked_for_a_name_that_could_be_an_option_or_a_command() {
    for (machine, slug) in [("-oProxy", "viec"), ("danh1", "a;b"), ("danh1", "../x")] {
        let refused = cloud().task_shell(machine, slug).await;
        assert_eq!(refused, Err(FleetError::bad_input("invalid task")));
    }
}
