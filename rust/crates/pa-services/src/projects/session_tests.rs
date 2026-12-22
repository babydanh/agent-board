//! Starting, stopping and waking sessions: the launch choice, the refusals, and the process kill.

use std::sync::Mutex;
use std::time::Duration;

use pa_os::supervisor::{ProbeResult, ProcessIdentity, StartTimeSource};
use serde_json::{Value, json};

use crate::ledger::db::SessionRow;
use crate::ledger::process::RunResult;
use crate::ledger::text::parse_time;

use super::engine_fakes::FakeSessions;
use super::error::ProjectError;
use super::git_fixture::node;
use super::ports::NodeReplica;
use super::ports::ReopenedChat;
use super::runner::{LiveAgent, Runner};
use super::session_start::start_session;
use super::session_stop::{
    StopDeps, kill_tree, own_lineage, pid_to_stop, probe, protected_pids, session_alive,
};
use super::session_wake::wake_session;
use super::test_support::{TempDir, ok};
use super::tree::{Fut, TreeNode};

fn user(error: ProjectError) -> String {
    match error {
        ProjectError::User(message) => message,
        other => format!("plain: {other}"),
    }
}

type Answer = Box<dyn Fn(&[String]) -> RunResult + Send + Sync>;

/// Runs nothing: records each argv and answers what `answer` says for it.
struct FakeRunner {
    answer: Answer,
    ran: Mutex<Vec<Vec<String>>>,
}

impl Runner for FakeRunner {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        _cwd: &'a str,
        _timeout: Duration,
    ) -> Fut<'a, RunResult> {
        self.ran.lock().unwrap().push(argv.to_vec());
        let result = (self.answer)(argv);
        Box::pin(async move { result })
    }
}

fn runner(result: RunResult) -> FakeRunner {
    FakeRunner {
        answer: Box::new(move |_| result.clone()),
        ran: Mutex::new(Vec::new()),
    }
}

fn failed(code: i64, stderr: &str) -> RunResult {
    RunResult {
        ok: false,
        code: Some(code),
        stderr: stderr.to_owned(),
        ..ok("")
    }
}

/// A folder `f1` with one repo `r1` and its checkout `k1`.
fn tree(root: &str) -> Vec<TreeNode> {
    vec![
        node("folder", "f1", root),
        node("repository", "r1", &format!("{root}/app")).with_text("parentId", "f1"),
        node("checkout", "k1", &format!("{root}/app")).with_text("parentId", "r1"),
    ]
}

fn start(node_id: &str, engine: &str, worktree: &str) -> Value {
    json!({ "nodeId": node_id, "engine": engine, "worktree": worktree, "taskName": "Sửa lỗi", "initialPrompt": "  go  " })
}

#[tokio::test]
async fn a_shared_start_should_open_the_engine_where_the_node_is() {
    let nodes = tree("C:/work");
    let sessions = FakeSessions::default();
    let stages = Mutex::new(Vec::new());
    let report = |stage: &'static str| stages.lock().unwrap().push(stage);
    let reply = start_session(
        &start("k1", "omp", "shared"),
        &nodes,
        &runner(ok("")),
        &sessions,
        &report,
    )
    .await
    .unwrap();
    assert_eq!(
        reply,
        json!({ "type": "projectSessionStartResult", "ok": true, "sessionId": "board-session-1", "checkout": "C:/work/app" })
    );
    assert_eq!(
        sessions.chats.lock().unwrap()[0],
        (
            "C:/work".to_owned(),
            "C:/work/app".to_owned(),
            "  go  ".to_owned()
        )
    );
    start_session(
        &start("r1", "claude", "shared"),
        &nodes,
        &runner(ok("")),
        &sessions,
        &report,
    )
    .await
    .unwrap();
    let started = sessions.started.lock().unwrap()[0].clone();
    assert_eq!(
        started,
        json!({ "cwd": "C:/work/app", "kind": "claude", "name": "claude-sua-loi", "args": ["--dangerously-skip-permissions"], "prompt": "go" })
    );
    assert_eq!(*stages.lock().unwrap(), ["launch", "launch"]);
}

#[tokio::test]
async fn a_start_should_refuse_what_node_refuses() {
    let nodes = tree("C:/work");
    let sessions = FakeSessions::default();
    let report = |_: &'static str| {};
    let run = runner(ok(""));
    let empty = json!({ "nodeId": "k1", "engine": "omp", "worktree": "shared", "taskName": "  " });
    assert_eq!(
        user(
            start_session(&empty, &nodes, &run, &sessions, &report)
                .await
                .unwrap_err()
        ),
        "Hãy nhập tên việc."
    );
    let ghost = start("ghost", "omp", "shared");
    assert_eq!(
        user(
            start_session(&ghost, &nodes, &run, &sessions, &report)
                .await
                .unwrap_err()
        ),
        "Không tìm thấy thư mục hoặc repo đã chọn."
    );
    let plain = vec![node("folder", "f1", "C:/plain")];
    let codex = start("f1", "codex", "shared");
    let error = start_session(&codex, &plain, &run, &sessions, &report)
        .await
        .unwrap_err();
    assert_eq!(
        user(error),
        "Thư mục này không phải repo git: các CLI ngoài omp cần repo. Hãy chọn OMP."
    );
    let protected = tree("D:/DuAnCaNhan/Project_QuanLyGiaiDau");
    let error = start_session(
        &start("r1", "omp", "shared"),
        &protected,
        &run,
        &sessions,
        &report,
    )
    .await
    .unwrap_err();
    assert_eq!(
        user(error),
        "Không thể dùng chung thư mục chính của Project_QuanLyGiaiDau. Hãy tạo worktree riêng."
    );
}

#[tokio::test]
async fn a_taken_agent_name_should_open_the_running_twin_or_explain() {
    let nodes = tree("C:/work");
    let report = |_: &'static str| {};
    let run = runner(ok(""));
    let twin = FakeSessions::default();
    twin.agents.lock().unwrap().push((
        "claude-sua-loi".to_owned(),
        LiveAgent {
            pane_id: "p9".to_owned(),
            cwd: "C:/work/app".to_owned(),
        },
    ));
    let reply = start_session(
        &start("r1", "claude", "shared"),
        &nodes,
        &run,
        &twin,
        &report,
    )
    .await
    .unwrap();
    assert_eq!(reply["sessionId"], "p9");
    assert!(
        twin.started.lock().unwrap().is_empty(),
        "no second agent starts"
    );
    let taken = FakeSessions {
        refusal: Some("herdr từ chối yêu cầu (agent_name_taken).".to_owned()),
        ..FakeSessions::default()
    };
    let error = start_session(
        &start("r1", "claude", "shared"),
        &nodes,
        &run,
        &taken,
        &report,
    )
    .await
    .unwrap_err();
    assert!(
        user(error)
            .starts_with("Tên phiên claude-sua-loi đang được một agent ở thư mục khác dùng.")
    );
}

#[tokio::test]
async fn a_separate_start_should_report_the_worktree_stage_and_gits_reason() {
    let root = TempDir::new("start-setup");
    let repo = root.join(&["app"]);
    let nodes = vec![
        node("folder", "f1", &root.join(&[])),
        node("repository", "r1", &repo).with_text("parentId", "f1"),
    ];
    let sessions = FakeSessions {
        script: Some(json!({ "argv": ["pnpm", "install"], "timeoutMs": 60000 })),
        ..FakeSessions::default()
    };
    let failing = failed(1, "boom\n");
    let stages = Mutex::new(Vec::new());
    let report = |stage: &'static str| stages.lock().unwrap().push(stage);
    let run = runner(failing);
    let error = start_session(
        &start("r1", "omp", "separate"),
        &nodes,
        &run,
        &sessions,
        &report,
    )
    .await
    .unwrap_err();
    // The fake git "fetch" fails first: the worktree stage reports git's reason.
    assert_eq!(user(error), "Không tải được origin/main: boom");
    assert_eq!(*stages.lock().unwrap(), ["worktree"]);
    assert_eq!(run.ran.lock().unwrap()[0], ["git", "fetch", "origin"]);
}

#[tokio::test]
async fn a_failing_setup_script_should_stop_a_separate_start() {
    let root = TempDir::new("start-script");
    let repo = root.join(&["app"]);
    let nodes = vec![
        node("folder", "f1", &root.join(&[])),
        node("repository", "r1", &repo).with_text("parentId", "f1"),
    ];
    let sessions = FakeSessions {
        script: Some(json!({ "argv": ["pnpm", "install"], "timeoutMs": 60000 })),
        ..FakeSessions::default()
    };
    let run = FakeRunner {
        answer: Box::new(|argv| match argv.get(1).map(String::as_str) {
            Some("show-ref") => failed(1, ""),
            Some("install") => failed(3, "  boom  "),
            _ => ok(""),
        }),
        ran: Mutex::new(Vec::new()),
    };
    let stages = Mutex::new(Vec::new());
    let report = |stage: &'static str| stages.lock().unwrap().push(stage);
    let error = start_session(
        &start("r1", "omp", "separate"),
        &nodes,
        &run,
        &sessions,
        &report,
    )
    .await
    .unwrap_err();
    assert_eq!(user(error), "Script chuẩn bị worktree thất bại: boom");
    assert_eq!(*stages.lock().unwrap(), ["worktree", "setup"]);
    let ran = run.ran.lock().unwrap().clone();
    assert_eq!(ran[2][..3], ["git", "worktree", "add"]);
    assert!(
        sessions.chats.lock().unwrap().is_empty(),
        "nothing launches"
    );
}

fn row(id: &str, pid: Option<i64>) -> SessionRow {
    SessionRow {
        session_id: id.to_owned(),
        pid,
        agent_kind: Some("main".to_owned()),
        ..SessionRow::default()
    }
}

/// When the rows below last wrote to the ledger.
const SEEN: &str = "2026-10-27 22:08:41";

/// A process that started `offset_ms` after the ledger time `at`; none given means the OS names no
/// start time.
fn running(at: Option<&str>, offset_ms: i64) -> ProbeResult {
    ProbeResult::Running(ProcessIdentity {
        pid: 42,
        image_name: "node.exe".to_owned(),
        image_name_truncated: false,
        start_time_ms: at
            .map(|at| u64::try_from(parse_time(Some(at)).unwrap() + offset_ms).unwrap()),
        start_time_source: StartTimeSource::FileTime,
        process_group_id: None,
    })
}

#[test]
fn a_stop_should_refuse_a_pid_another_process_holds_now_and_one_it_cannot_verify() {
    let seen = SessionRow {
        last_seen: Some(SEEN.to_owned()),
        started_at: Some("2026-10-27 21:00:00".to_owned()),
        ..row("s", Some(42))
    };
    let stop = |row: &SessionRow, found: &ProbeResult| {
        let deps = StopDeps {
            probe: &|_| found.clone(),
            protected: &[],
        };
        pid_to_stop("s", std::slice::from_ref(row), &deps).map_err(user)
    };
    let recycled = Err(
        "Tiến trình của phiên đã dừng: mã tiến trình của nó nay thuộc chương trình khác."
            .to_owned(),
    );
    let unproven = Err(
        "Không xác minh được tiến trình này có phải của phiên hay không nên không dừng.".to_owned(),
    );
    // The ledger's text drops the milliseconds: a start in the same second is the session's.
    let same_second = running(Some(SEEN), 999);
    let later = running(Some(SEEN), 2_000);
    assert_eq!(stop(&seen, &same_second), Ok(42));
    assert_eq!(stop(&seen, &later), recycled);
    assert!(!session_alive(&later, &seen));
    // omp's idle sessions move only their heartbeat.
    let beating = SessionRow {
        heartbeat: Some("2026-10-27 22:09:00".to_owned()),
        ..seen.clone()
    };
    assert_eq!(stop(&beating, &later), Ok(42));
    // agy's hook keeps the pid it knew while any process holds it, and writes it with a new time.
    let agy = SessionRow {
        agent_kind: Some("agy".to_owned()),
        ..seen.clone()
    };
    assert_eq!(stop(&agy, &same_second), recycled);
    let mut own = same_second.clone();
    if let ProbeResult::Running(identity) = &mut own {
        identity.image_name = "agy.exe".to_owned();
    }
    assert_eq!(stop(&agy, &own), Ok(42));
    let untimed = row("s", Some(42));
    let unknown = ProbeResult::Unknown("access denied".to_owned());
    for (row, found) in [
        (&untimed, &later),
        (&seen, &running(None, 0)),
        (&seen, &unknown),
    ] {
        assert_eq!(stop(row, found), unproven);
        assert!(session_alive(found, row), "shown as before");
    }
}

#[test]
fn a_stop_should_refuse_ended_sub_unknown_own_and_dead_sessions() {
    let lineage = own_lineage();
    assert_eq!(lineage[0], i64::from(std::process::id()));
    let deps = StopDeps {
        probe: &|pid| match pid {
            42 => running(Some(SEEN), -1),
            _ => ProbeResult::Absent,
        },
        protected: &lineage,
    };
    let ended = SessionRow {
        ended_at: Some("t".to_owned()),
        ..row("a", Some(42))
    };
    let sub = SessionRow {
        agent_kind: Some("SUB".to_owned()),
        ..row("b", Some(42))
    };
    let rows = [
        ended,
        sub,
        row("c", None),
        row("d", Some(lineage[0])),
        row("e", Some(7)),
        SessionRow {
            last_seen: Some(SEEN.to_owned()),
            ..row("f", Some(42))
        },
    ];
    let refusal = |id: &str| user(pid_to_stop(id, &rows, &deps).unwrap_err());
    assert_eq!(refusal("a"), "Phiên này đã kết thúc.");
    assert_eq!(refusal("ghost"), "Phiên này đã kết thúc.");
    assert_eq!(
        refusal("b"),
        "Subagent chạy chung tiến trình với phiên cha: tắt phiên cha để dừng nó."
    );
    assert_eq!(
        refusal("c"),
        "Sổ hoạt động không ghi tiến trình của phiên này."
    );
    assert_eq!(refusal("d"), "Đây là tiến trình của chính board.");
    assert_eq!(refusal("e"), "Tiến trình của phiên đã dừng.");
    assert_eq!(pid_to_stop("f", &rows, &deps).unwrap(), 42);
}

/// A child that sleeps for a minute, spawned by this test.
fn sleeper() -> std::process::Child {
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new(pa_os::system::system_program("PING.EXE"));
        command.args(["-n", "60", "127.0.0.1"]);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = std::process::Command::new("sleep");
        command.arg("60");
        command
    };
    command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

#[tokio::test]
async fn kill_tree_should_end_a_sleeper_child() {
    let mut child = sleeper();
    let pid = i64::from(child.id());
    assert!(matches!(probe(pid), ProbeResult::Running(_)));
    kill_tree(pid);
    let mut ended = false;
    for _ in 0..100 {
        if child.try_wait().unwrap().is_some() {
            ended = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if !ended {
        let _ = child.kill();
    }
    let _ = child.wait();
    assert!(ended, "the sleeper was not killed");
}

fn ended(id: &str, kind: &str, cwd: &str) -> SessionRow {
    SessionRow {
        session_id: id.to_owned(),
        agent_kind: Some(kind.to_owned()),
        cwd: Some(cwd.to_owned()),
        ended_at: Some("2026-01-01T00:00:00.000Z".to_owned()),
        session_file: Some("C:/t/omp.jsonl".to_owned()),
        ..SessionRow::default()
    }
}

#[tokio::test]
async fn a_wake_should_reopen_the_board_chat_or_resume_in_herdr() {
    let rows = [
        ended("2026-0101-ABCD-1234ef", "claude-code", "C:/w"),
        ended("omp-1", "main", "C:/w"),
        row("live", Some(1)),
    ];
    let dirs = |dir: &str| dir == "C:/w";
    let sessions = FakeSessions::default();
    let target = wake_session("2026-0101-ABCD-1234ef", " hi ", &rows, &sessions, &dirs)
        .await
        .unwrap();
    assert_eq!(Value::Object(target), json!({ "paneId": "pane-7" }));
    let input = sessions.started.lock().unwrap()[0].clone();
    assert_eq!(
        input,
        json!({ "cwd": "C:/w", "kind": "claude", "name": "claude-cd1234ef", "args": ["--resume", "2026-0101-ABCD-1234ef"], "prompt": "hi" })
    );
    let board = FakeSessions {
        reopened: Some(ReopenedChat {
            folder: "C:/w".to_owned(),
            session_id: "b-1".to_owned(),
        }),
        ..FakeSessions::default()
    };
    let target = wake_session("omp-1", "", &rows, &board, &dirs)
        .await
        .unwrap();
    assert_eq!(
        Value::Object(target),
        json!({ "boardSessionId": "b-1", "folder": "C:/w" })
    );
    let running = wake_session("live", "", &rows, &board, &dirs)
        .await
        .unwrap_err();
    assert_eq!(user(running), "Phiên này vẫn đang chạy.");
    let no_dir = |_: &str| false;
    let gone = wake_session("omp-1", "", &rows, &sessions, &no_dir)
        .await
        .unwrap_err();
    assert_eq!(user(gone), "Thư mục của phiên không còn nữa.");
}

#[test]
fn the_node_process_the_replica_names_should_never_be_stopped() {
    // Node is the host's child, not its ancestor: only the replica names it.
    let replica = NodeReplica {
        node_pid: Some(4242),
        ..NodeReplica::default()
    };
    let protected = protected_pids(&replica);
    assert!(protected.contains(&4242));
    assert!(protected.contains(&i64::from(std::process::id())));
}
