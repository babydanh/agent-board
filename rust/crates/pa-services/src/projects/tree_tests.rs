//! Ports of the tree cases of `server/__tests__/projects.test.ts` and
//! `boardAgentStatus.test.ts`, plus the node key order Node's insertion gives.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use chrono::{Local, TimeZone};
use pa_protocol::messages::LedgerOverlapScan;
use serde_json::json;

use crate::ledger::db::{EventRow, PendingRow, SessionRow};
use crate::ledger::git::{RepoScan, WorktreeState};
use crate::ledger::process::RunResult;
use crate::ledger::text::normalize_path;

use super::paths;
use super::progress::{SessionFacts, SessionProgress, TranscriptFacts};
use super::reads::ProjectReads;
use super::store::{ProjectStore, ProjectStoreOptions};
use super::test_support::{FakeSource, TempDir, ok, session_row};
use super::tree::{
    AgentReplica, HerdrProjectSession, TitledRow, TreeCaches, TreeNode, TreeRequest,
    board_agent_status, build_tree, herdr_project_sessions, link_herdr_panes, parent_sessions,
    with_dead_processes_ended, with_recently_ended,
};

fn store(root: &TempDir) -> ProjectStore {
    ProjectStore::new(ProjectStoreOptions {
        file_path: root.path().join("projects.json"),
        recent_folders: Box::new(Vec::new),
        folder_names: Box::new(HashMap::new),
    })
}

fn real(path: &str) -> String {
    let real = std::fs::canonicalize(path).unwrap();
    let text = real.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

fn worktree(path: &str, branch: &str, is_main: bool) -> WorktreeState {
    WorktreeState {
        path: normalize_path(path),
        name: paths::basename(path).to_owned(),
        branch: Some(branch.to_owned()),
        head: "abc".to_owned(),
        is_main,
        ahead: 3,
        behind: 2,
        dirty_count: 1,
        dirty_files: Vec::new(),
        merged: false,
        has_upstream: false,
        unpushed: None,
        last_commit_subject: String::new(),
        last_commit_at: None,
        git_error: None,
    }
}

fn failed() -> RunResult {
    RunResult {
        ok: false,
        code: Some(128),
        ..ok("")
    }
}

fn overlap(a: &str, b: &str) -> LedgerOverlapScan {
    serde_json::from_value(json!({
        "repo": a, "state": "done", "startedAt": null, "finishedAt": null, "base": "origin/main", "lanes": 2,
        "pairs": [{"a": a, "b": b, "aLabel": "main", "bLabel": "feature",
            "conflicts": [{"file": "src/main.ts", "hunks": []}], "auto": []}],
        "main": [], "pending": [], "complete": true, "error": null
    }))
    .unwrap()
}

fn find<'a>(nodes: &'a [TreeNode], kind: &str, key: &str, value: &str) -> &'a TreeNode {
    nodes
        .iter()
        .find(|node| node.text("kind") == Some(kind) && node.text(key) == Some(value))
        .unwrap_or_else(|| panic!("no {kind} with {key} = {value}"))
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap()
}

/// The Node test's fixture: a folder holding a repo with one linked worktree.
struct FullTree {
    root: TempDir,
    folder: String,
    repo: String,
    worktree: String,
}

fn full_tree() -> (FullTree, FakeSource) {
    let root = TempDir::new("tree-full");
    let folder = root.join(&["folder"]);
    let repo = root.join(&["folder", "repo"]);
    let worktree_path = root.join(&["folder", "repo", ".worktrees", "feature"]);
    std::fs::create_dir_all(Path::new(&repo).join(".git")).unwrap();
    std::fs::create_dir_all(&worktree_path).unwrap();
    // New files are counted from disk: 3 lines in each checkout.
    std::fs::write(Path::new(&repo).join("new.txt"), "a\nb\nc\n").unwrap();
    std::fs::write(Path::new(&worktree_path).join("new.txt"), "a\nb\nc").unwrap();
    let session = SessionRow {
        pid: Some(1),
        cwd: Some(worktree_path.clone()),
        agent_name: Some("Implement tree".to_owned()),
        started_at: Some("2026-10-20".to_owned()),
        last_seen: Some("2026-10-20".to_owned()),
        state: Some("working".to_owned()),
        ..session_row("session-1")
    };
    let edited = Path::new(&worktree_path).join("src").join("main.ts");
    let (repo_scan, worktree_scan) = (repo.clone(), worktree_path.clone());
    let source = FakeSource {
        sessions: Mutex::new(vec![session]),
        events: vec![EventRow {
            id: 1,
            ts: "2026-10-20".to_owned(),
            session_id: "session-1".to_owned(),
            kind: "edit".to_owned(),
            tool: Some("Edit".to_owned()),
            path: Some(edited.to_string_lossy().into_owned()),
            ..EventRow::default()
        }],
        pending: vec![PendingRow {
            checkout: worktree_path.clone(),
            session_id: Some("session-1".to_owned()),
            branch: Some("feature".to_owned()),
            dirty: 1,
            unpushed: 0,
            not_in_main: 0,
            has_remote: true,
            ts: "2026-10-20".to_owned(),
        }],
        git: Box::new(|_, args| match args {
            ["diff", "--numstat", ..] => ok("1\t2\tsrc/main.ts\0"),
            ["ls-files", ..] => ok("new.txt\0"),
            _ => failed(),
        }),
        repo: Box::new(move |_| RepoScan::Repo {
            worktrees: vec![
                worktree(&repo_scan, "main", true),
                worktree(&worktree_scan, "feature", false),
            ],
        }),
        overlap: vec![overlap(&repo, &worktree_path)],
        ..FakeSource::default()
    };
    (
        FullTree {
            root,
            folder,
            repo,
            worktree: worktree_path,
        },
        source,
    )
}

#[tokio::test]
async fn builds_folder_repo_worktree_and_ledger_session_rows_from_disk_and_a_ledger_source() {
    let (fixture, source) = full_tree();
    let store = store(&fixture.root);
    let project = store.create_project("Test", None).await.unwrap();
    store
        .add_folder(&project.id, &fixture.folder, None)
        .await
        .unwrap();
    let tree = build_tree(
        &store,
        &TreeCaches::default(),
        &source,
        &TreeRequest::default(),
    )
    .await
    .unwrap();
    let nodes = &tree.nodes;

    let project_node = find(nodes, "project", "name", "Test");
    assert_eq!(
        (
            project_node.number("additions"),
            project_node.number("deletions")
        ),
        (Some(8), Some(4))
    );
    assert_eq!(
        find(nodes, "folder", "name", "folder").text("path"),
        Some(real(&fixture.folder).as_str())
    );
    let repository = find(nodes, "repository", "name", "repo");
    assert_eq!(repository.text("path"), Some(real(&fixture.repo).as_str()));
    assert_eq!(repository.flag("overlap"), Some(true));
    let main = find(nodes, "checkout", "branch", "main");
    assert_eq!(
        (
            main.flag("dirty"),
            main.number("ahead"),
            main.number("behind"),
            main.number("additions"),
            main.number("deletions")
        ),
        (Some(true), Some(3), Some(2), Some(4), Some(2))
    );
    assert_eq!(
        main.texts("overlappingWorktrees"),
        Some(&[normalize_path(&fixture.worktree)][..])
    );
    let untracked = find(nodes, "file-agg", "name", "new.txt");
    assert_eq!(
        (untracked.number("additions"), untracked.number("deletions")),
        (Some(3), Some(0))
    );
    // The session's cwd is inside both checkouts (feature nests under main): only the deeper one owns it.
    let sessions: Vec<&TreeNode> = nodes
        .iter()
        .filter(|node| node.text("kind") == Some("session"))
        .collect();
    assert_eq!(sessions.len(), 1);

    // Key order and values as Node's object insertion writes them.
    let feature_id = normalize_path(&fixture.worktree);
    let repo_n = quoted(&normalize_path(&fixture.repo));
    let feature = find(nodes, "checkout", "branch", "feature");
    assert_eq!(
        serde_json::to_string(feature).unwrap(),
        format!(
            r#"{{"id":{f},"parentId":{r},"kind":"checkout","name":"feature","path":{f},"branch":"feature","dirty":true,"ahead":3,"behind":2,"additions":4,"deletions":2,"overlap":true,"pendingWork":true,"overlappingWorktrees":[{repo_n}]}}"#,
            f = quoted(&feature_id),
            r = quoted(&real(&fixture.repo)),
        )
    );
    let tracked = find(
        nodes,
        "file-agg",
        "id",
        &format!("file:{feature_id}:src/main.ts"),
    );
    assert_eq!(
        serde_json::to_string(tracked).unwrap(),
        format!(
            r#"{{"id":{id},"parentId":{f},"kind":"file-agg","name":"main.ts","path":{p},"overlap":true,"additions":1,"deletions":2,"pendingWork":false,"overlappingWorktrees":[{repo_n}]}}"#,
            id = quoted(&format!("file:{feature_id}:src/main.ts")),
            f = quoted(&feature_id),
            p = quoted(&paths::resolve_from(&feature_id, "src/main.ts")),
        )
    );
    // The session's own lines are only the changed files it edited (main.ts), not its checkout's total (4/2).
    assert_eq!(
        serde_json::to_string(sessions[0]).unwrap(),
        format!(
            r#"{{"id":"omp:session-1","parentId":{f},"kind":"session","name":"Implement tree","engine":"omp","agentKind":"omp","sessionId":"session-1","state":"running","title":"Implement tree","path":{cwd},"additions":1,"deletions":2,"overlap":false,"pendingWork":false}}"#,
            f = quoted(&feature_id),
            cwd = quoted(&fixture.worktree),
        )
    );
}

#[tokio::test]
async fn scans_a_linked_worktree_through_its_main_repo_but_keeps_a_submodule_as_its_own_repo() {
    let root = TempDir::new("tree-mains");
    let folder = root.join(&["folder"]);
    let repo = root.join(&["folder", "repo"]);
    let worktree_path = root.join(&["folder", "repo", ".worktrees", "feature"]);
    let submodule = root.join(&["folder", "repo", "vendor", "lib"]);
    let admin = Path::new(&repo)
        .join(".git")
        .join("worktrees")
        .join("feature");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(&worktree_path).unwrap();
    std::fs::create_dir_all(&submodule).unwrap();
    std::fs::write(
        Path::new(&worktree_path).join(".git"),
        format!("gitdir: {}\n", admin.display()),
    )
    .unwrap();
    std::fs::write(
        Path::new(&submodule).join(".git"),
        "gitdir: ../../.git/modules/lib\n",
    )
    .unwrap();
    let source = FakeSource {
        repos_listed: Some(vec![repo.clone(), worktree_path, submodule.clone()]),
        ..FakeSource::default()
    };
    let store = store(&root);
    let project = store.create_project("Test", None).await.unwrap();
    store.add_folder(&project.id, &folder, None).await.unwrap();
    build_tree(
        &store,
        &TreeCaches::default(),
        &source,
        &TreeRequest::default(),
    )
    .await
    .unwrap();
    let mut scanned: Vec<String> = source
        .scanned
        .lock()
        .unwrap()
        .iter()
        .map(|path| paths::resolve(path))
        .collect();
    scanned.sort();
    let mut expected = vec![paths::resolve(&repo), paths::resolve(&submodule)];
    expected.sort();
    assert_eq!(scanned, expected);
}

fn pane(id: &str, cwd: &str, title: &str) -> HerdrProjectSession {
    HerdrProjectSession {
        id: id.to_owned(),
        cwd: cwd.to_owned(),
        status: "sleeping".to_owned(),
        title: title.to_owned(),
        ..HerdrProjectSession::default()
    }
}

#[tokio::test]
async fn gives_a_herdr_pane_no_ledger_session_joins_what_its_transcript_says() {
    let root = TempDir::new("tree-pane-facts");
    let folder = root.join(&["folder"]);
    std::fs::create_dir(&folder).unwrap();
    let cwd = real(&folder);
    let store = store(&root);
    let project = store.create_project("Test", None).await.unwrap();
    store.add_folder(&project.id, &folder, None).await.unwrap();
    let file = "C:/s/2026-10-27T08-04-52-332Z_01a17c64-05ec-7096-9639-6d082d87aec8.jsonl";
    let source = FakeSource {
        facts: Some(Box::new(|_| TranscriptFacts {
            progress: Some(SessionProgress {
                done: 1,
                total: 3,
                current: Some("Thêm animation".to_owned()),
                blocked: None,
            }),
            request: Some("làm animation nhân vật".to_owned()),
            last_request: Some("làm tiếp".to_owned()),
            interrupted: Some("You've hit your session limit".to_owned()),
            last_reply: Some("Đã thêm 2/3 animation.".to_owned()),
            ..TranscriptFacts::default()
        })),
        ..FakeSource::default()
    };
    let request = TreeRequest {
        sessions_only: true,
        herdr_sessions: vec![
            HerdrProjectSession {
                session_file: Some(file.to_owned()),
                ..pane("zz:1", &cwd, "3d6cdbd2")
            },
            pane("w1:p2", &cwd, "Không có transcript"),
            HerdrProjectSession {
                session_id: Some("5320e2e5-e5ac-4fe5-94b2-ce1e84d6ed51".to_owned()),
                ..pane("w1:p3", &cwd, "Claude")
            },
        ],
        ..TreeRequest::default()
    };
    let tree = build_tree(&store, &TreeCaches::default(), &source, &request)
        .await
        .unwrap();
    let asleep = find(&tree.nodes, "session", "id", "herdr:zz:1");
    assert_eq!(
        serde_json::to_string(asleep).unwrap(),
        format!(
            r#"{{"id":"herdr:zz:1","parentId":{parent},"kind":"session","name":"3d6cdbd2","engine":"herdr","agentKind":"herdr","sessionId":"zz:1","state":"sleeping","title":"3d6cdbd2","path":{cwd},"progress":{{"done":1,"total":3,"current":"Thêm animation"}},"request":"làm animation nhân vật","lastRequest":"làm tiếp","interrupted":"You've hit your session limit","lastReply":"Đã thêm 2/3 animation.","transcriptId":"01a17c64-05ec-7096-9639-6d082d87aec8","additions":0,"deletions":0,"overlap":false,"pendingWork":false}}"#,
            parent = quoted(
                find(&tree.nodes, "folder", "name", "folder")
                    .text("id")
                    .unwrap()
            ),
            cwd = quoted(&cwd),
        )
    );
    let bare = find(&tree.nodes, "session", "id", "herdr:w1:p2");
    assert!(bare.text("request").is_none() && bare.text("transcriptId").is_none());
    let claude = find(&tree.nodes, "session", "id", "herdr:w1:p3");
    assert_eq!(
        claude.text("transcriptId"),
        Some("5320e2e5-e5ac-4fe5-94b2-ce1e84d6ed51")
    );
    assert_eq!(*source.facts_read.lock().unwrap(), vec![file.to_owned()]);
}

#[tokio::test]
async fn keeps_a_session_in_a_worktree_beside_its_folder_in_the_quick_tree() {
    let root = TempDir::new("tree-beside");
    let base = real(&root.path().to_string_lossy());
    let repo = format!("{base}{}repo", std::path::MAIN_SEPARATOR);
    let worktree_path = Path::new(&base).join("repo.worktrees").join("feature");
    let elsewhere = Path::new(&base).join("elsewhere");
    let admin = Path::new(&repo)
        .join(".git")
        .join("worktrees")
        .join("feature");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(&worktree_path).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(
        worktree_path.join(".git"),
        format!("gitdir: {}\n", admin.display()),
    )
    .unwrap();
    let store = store(&root);
    let project = store.create_project("Test", None).await.unwrap();
    store.add_folder(&project.id, &repo, None).await.unwrap();
    let request = TreeRequest {
        sessions_only: true,
        herdr_sessions: vec![
            pane(
                "w1:p1",
                &worktree_path.to_string_lossy(),
                "Ngủ trong worktree",
            ),
            HerdrProjectSession {
                status: "idle".to_owned(),
                ..pane("w1:p2", &elsewhere.to_string_lossy(), "Ngoài thư mục")
            },
        ],
        ..TreeRequest::default()
    };
    let tree = build_tree(
        &store,
        &TreeCaches::default(),
        &FakeSource::default(),
        &request,
    )
    .await
    .unwrap();
    let folder_id = find(&tree.nodes, "folder", "kind", "folder")
        .text("id")
        .unwrap()
        .to_owned();
    let sessions: Vec<(String, String)> = tree
        .nodes
        .iter()
        .filter(|node| node.text("kind") == Some("session"))
        .map(|node| {
            (
                node.text("id").unwrap().to_owned(),
                node.text("parentId").unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(sessions, vec![("herdr:w1:p1".to_owned(), folder_id)]);
}

fn with(id: &str, edit: impl FnOnce(&mut SessionRow)) -> SessionRow {
    let mut row = session_row(id);
    edit(&mut row);
    row
}

fn file(row: &mut SessionRow, pid: i64, kind: &str, session_file: Option<&str>) {
    row.pid = Some(pid);
    row.agent_kind = Some(kind.to_owned());
    row.session_file = session_file.map(str::to_owned);
}

#[test]
fn links_a_subagent_to_the_live_session_whose_transcript_folder_holds_its_file() {
    let rows = vec![
        with("main-1", |r| {
            file(r, 7, "main", Some(r"C:\s\2026-10-16T03_01a1.jsonl"));
        }),
        with("sub-1", |r| {
            file(
                r,
                7,
                "sub",
                Some("c:/s/2026-10-16T03_01a1/ScoutWebAppUi.jsonl"),
            );
        }),
        // A subagent of a subagent belongs to the deeper transcript.
        with("sub-2", |r| {
            file(
                r,
                7,
                "sub",
                Some(r"C:\s\2026-10-16T03_01a1\ScoutWebAppUi\Deeper.jsonl"),
            );
        }),
        // No file: the live main session in the same process.
        with("sub-3", |r| file(r, 7, "sub", None)),
        // A same-named prefix that is not its folder does not count.
        with("main-2", |r| {
            file(r, 8, "main", Some(r"C:\s\2026-10-16T03_01a1-other.jsonl"));
        }),
        with("sub-old", |r| {
            file(r, 7, "sub", Some(r"C:\s\gone\X.jsonl"));
            r.ended_at = Some("2026-10-16".to_owned());
        }),
    ];
    let expected: HashMap<String, String> =
        [("sub-1", "main-1"), ("sub-2", "sub-1"), ("sub-3", "main-1")]
            .into_iter()
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .collect();
    assert_eq!(parent_sessions(&rows), expected);
}

#[test]
fn leaves_a_subagent_without_a_file_unlinked_when_its_process_holds_two_main_sessions() {
    let rows = vec![
        with("main-a", |r| file(r, 12, "main", Some(r"C:\s\a.jsonl"))),
        with("main-b", |r| file(r, 12, "main", Some(r"C:\s\b.jsonl"))),
        with("sub-x", |r| file(r, 12, "sub", None)),
    ];
    assert!(!parent_sessions(&rows).contains_key("sub-x"));
}

#[test]
fn gives_a_live_session_the_herdr_pane_reporting_its_transcript_or_id() {
    let rows: Vec<TitledRow> = vec![
        with("omp-1", |r| {
            r.session_file = Some(r"C:\s\a.jsonl".to_owned());
        }),
        session_row("claude-1"),
        with("ended", |r| {
            r.session_file = Some(r"C:\s\old.jsonl".to_owned());
            r.ended_at = Some("2026-10-20".to_owned());
        }),
    ]
    .into_iter()
    .map(TitledRow::from)
    .collect();
    let working = |id: &str| HerdrProjectSession {
        status: "working".to_owned(),
        ..pane(id, "C:/w", id)
    };
    let (linked, panes) = link_herdr_panes(
        rows,
        vec![
            HerdrProjectSession {
                session_file: Some("c:/s/a.jsonl".to_owned()),
                ..working("w1:p1")
            },
            HerdrProjectSession {
                session_id: Some("claude-1".to_owned()),
                ..working("w1:p2")
            },
            HerdrProjectSession {
                session_file: Some(r"C:\s\old.jsonl".to_owned()),
                ..working("w1:p3")
            },
            working("w1:p4"),
        ],
    );
    let joined: Vec<Option<String>> = linked.iter().map(|row| row.herdr_pane_id.clone()).collect();
    assert_eq!(
        joined,
        vec![Some("w1:p1".to_owned()), Some("w1:p2".to_owned()), None]
    );
    let left: Vec<&str> = panes.iter().map(|pane| pane.id.as_str()).collect();
    assert_eq!(left, vec!["w1:p3", "w1:p4"]);
}

fn now() -> i64 {
    Local
        .with_ymd_and_hms(2026, 10, 27, 12, 0, 0)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

fn ended(id: &str, at: &str) -> SessionRow {
    with(id, |r| r.ended_at = Some(at.to_owned()))
}

fn ids(rows: &[SessionRow]) -> Vec<&str> {
    rows.iter().map(|row| row.session_id.as_str()).collect()
}

#[test]
fn keeps_live_sessions_and_main_sessions_that_ended_within_a_day() {
    let rows = vec![
        session_row("live"),
        ended("ended-1h", "2026-10-27 11:00:00"),
        ended("ended-2d", "2026-10-25 11:00:00"),
        with("sub-1h", |r| {
            r.agent_kind = Some("sub".to_owned());
            r.ended_at = Some("2026-10-27 11:00:00".to_owned());
        }),
        ended("bad-time", "2026-10-27"),
    ];
    assert_eq!(
        ids(&with_recently_ended(rows, &[], now())),
        vec!["live", "ended-1h"]
    );
}

#[test]
fn leaves_out_an_ended_session_a_herdr_pane_already_lists_as_sleeping() {
    let rows = vec![
        with("by-file", |r| {
            r.session_file = Some(r"C:\s\a.jsonl".to_owned());
            r.ended_at = Some("2026-10-27 11:00:00".to_owned());
        }),
        ended("by-id", "2026-10-27 11:00:00"),
        ended("alone", "2026-10-27 11:00:00"),
    ];
    let panes = vec![
        HerdrProjectSession {
            session_file: Some("c:/s/a.jsonl".to_owned()),
            ..pane("w:p1", "C:/w", "a")
        },
        HerdrProjectSession {
            session_id: Some("by-id".to_owned()),
            ..pane("w:p2", "C:/w", "b")
        },
    ];
    assert_eq!(
        ids(&with_recently_ended(rows, &panes, now())),
        vec!["alone"]
    );
    let id = "3d6cdbd2-f152-406b-98d2-c936b1a582b8";
    let claude = vec![with(id, |r| {
        r.agent_kind = Some("claude".to_owned());
        r.ended_at = Some("2026-10-27 11:00:00".to_owned());
    })];
    let holder = vec![HerdrProjectSession {
        session_file: Some(format!(r"C:\Users\me\.claude\projects\V--w\{id}.jsonl")),
        ..pane("w:p1", "C:/w", "a")
    }];
    assert_eq!(with_recently_ended(claude, &holder, now()).len(), 0);
}

#[test]
fn keeps_only_the_20_newest_ended_sessions() {
    let rows: Vec<SessionRow> = (0..22)
        .map(|minute| {
            ended(
                &format!("e{minute}"),
                &format!("2026-10-27 11:{minute:02}:00"),
            )
        })
        .collect();
    let kept = with_recently_ended(rows, &[], now());
    assert_eq!(kept.len(), 20);
    assert!(!ids(&kept).contains(&"e0") && !ids(&kept).contains(&"e1"));
}

#[test]
fn ends_a_live_row_whose_process_is_gone_when_it_was_last_seen() {
    let rows = vec![
        with("alive", |r| r.pid = Some(1)),
        with("killed", |r| {
            r.pid = Some(2);
            r.last_seen = Some("2026-10-27 22:08:41".to_owned());
            r.started_at = Some("2026-10-27 21:22:10".to_owned());
        }),
        with("killed-early", |r| {
            r.pid = Some(3);
            r.started_at = Some("2026-10-27 21:00:00".to_owned());
        }),
        with("no-time", |r| r.pid = Some(4)),
        with("ended", |r| {
            r.pid = Some(5);
            r.ended_at = Some("2026-10-27 20:00:00".to_owned());
        }),
    ];
    let ended = with_dead_processes_ended(rows, |pid, _| Some(pid == 1));
    let pairs: Vec<(&str, Option<&str>)> = ended
        .iter()
        .map(|row| (row.session_id.as_str(), row.ended_at.as_deref()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("alive", None),
            ("killed", Some("2026-10-27 22:08:41")),
            ("killed-early", Some("2026-10-27 21:00:00")),
            ("ended", Some("2026-10-27 20:00:00")),
        ]
    );
}

#[test]
fn keeps_a_sleeping_pane_transcript_and_sleep_time() {
    let sessions = herdr_project_sessions(Some(&json!({
        "agents": [{"paneId": "w:p1", "cwd": "C:/w", "status": "working", "name": "omp"}, {"paneId": "w:p2"}],
        "sleeping": [{"paneId": "w:p3", "cwd": "C:/w", "title": "Excel", "sessionFile": "C:/s/a.jsonl", "sleptAt": "2026-10-27T03:00:00.000Z"}],
    })));
    assert_eq!(
        sessions,
        vec![
            HerdrProjectSession {
                status: "working".to_owned(),
                ..pane("w:p1", "C:/w", "omp")
            },
            HerdrProjectSession {
                session_file: Some("C:/s/a.jsonl".to_owned()),
                slept_at: Some("2026-10-27T03:00:00.000Z".to_owned()),
                ..pane("w:p3", "C:/w", "Excel")
            },
        ]
    );
    assert_eq!(herdr_project_sessions(None), Vec::new());
}

#[test]
fn board_agent_status_should_put_a_prompt_first_then_a_question_then_rest_or_work() {
    let agent = |waiting: bool, permission: bool, tools: &[&str]| AgentReplica {
        is_waiting: waiting,
        permission_sent: permission,
        active_tool_names: tools.iter().map(|tool| (*tool).to_owned()).collect(),
        ..AgentReplica::default()
    };
    assert_eq!(
        board_agent_status(&agent(false, true, &["Bash"])),
        "permission"
    );
    assert_eq!(
        board_agent_status(&agent(false, false, &["AskUserQuestion"])),
        "waiting_input"
    );
    assert_eq!(board_agent_status(&agent(true, false, &[])), "waiting");
    assert_eq!(
        board_agent_status(&agent(false, false, &["Read"])),
        "running"
    );
}

#[tokio::test]
async fn sockets_refreshing_together_should_share_one_build_until_a_change_forgets_it() {
    let root = TempDir::new("tree-reuse");
    let repo = root.join(&["repo"]);
    std::fs::create_dir_all(Path::new(&repo).join(".git")).unwrap();
    let reads = ProjectReads::from_parts(
        store(&root),
        SessionFacts::with_projects_dir(root.path().join("claude")),
    );
    let project = reads.store.create_project("Test", None).await.unwrap();
    reads
        .store
        .add_folder(&project.id, &repo, None)
        .await
        .unwrap();
    let source = FakeSource {
        repos_listed: Some(vec![repo.clone()]),
        ..FakeSource::default()
    };
    let request = TreeRequest::default();
    let (first, second) =
        tokio::join!(reads.tree(&source, &request), reads.tree(&source, &request));
    assert_eq!(first.unwrap().nodes, second.unwrap().nodes);
    reads.tree(&source, &request).await.unwrap();
    assert_eq!(source.scanned.lock().unwrap().len(), 1);
    reads.forget();
    reads.tree(&source, &request).await.unwrap();
    assert_eq!(source.scanned.lock().unwrap().len(), 2);
}
