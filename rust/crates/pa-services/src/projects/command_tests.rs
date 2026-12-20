//! The pure command modules: replies, slugs, comments, node commands, settings layers, images.

use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::commands;
use super::comments::plan_comment;
use super::engine_fakes::FakePorts;
use super::error::ProjectError;
use super::git_fixture::node;
use super::image::save_prompt_image;
use super::paths;
use super::ports::FolderSettings;
use super::replies::{FALLBACK_REQUEST_ID, request_failure, request_id};
use super::settings::{Change, Layers, SettingsFile, apply_effective, change, resolve};
use super::slug::{agent_name, task_slug};
use super::store::{ProjectStore, ProjectStoreOptions};
use super::test_support::TempDir;
use super::tree::TreeNode;

fn user(error: ProjectError) -> String {
    match error {
        ProjectError::User(message) => message,
        other => format!("plain: {other}"),
    }
}

#[test]
fn a_failure_should_take_each_request_types_shape() {
    let diff = json!({ "type": "projectDiffRequest", "checkout": "C:/x", "scope": "weird" });
    let reply = request_failure(&diff, "r1", None);
    assert_eq!(reply["scope"], "uncommitted");
    assert_eq!(reply["reason"], "Không thể thực hiện yêu cầu Project.");
    let tree = request_failure(&json!({ "type": "projectTreeRequest" }), "r1", Some("x"));
    assert_eq!(
        tree,
        json!({ "type": "projectCommandResult", "requestId": "r1", "command": "create", "ok": false, "reason": "x" })
    );
    let stop = request_failure(&json!({ "type": "projectSessionStop" }), "r1", None);
    assert_eq!(stop["reason"], "Không thể tắt phiên.");
    let settings = request_failure(
        &json!({ "type": "projectSettingsRequest", "nodeId": "n" }),
        "r1",
        Some("x"),
    );
    assert_eq!(
        settings,
        json!({ "type": "projectSettings", "requestId": "r1", "nodeId": "n", "values": {}, "sources": {} })
    );
    let compare = request_failure(
        &json!({ "type": "projectBranchCompareRequest", "branchA": "a" }),
        "r1",
        None,
    );
    assert_eq!(
        compare["a"],
        json!({ "branch": "a", "head": "", "lastCommitAt": null, "lastCommitSubject": null, "dirtyFiles": [] })
    );
    assert_eq!(request_id(&json!({ "requestId": 3 })), FALLBACK_REQUEST_ID);
}

#[test]
fn slugs_should_fold_vietnamese_and_cut_cleanly() {
    assert_eq!(
        task_slug("Sửa lỗi Đăng nhập — bước 2!"),
        "sua-loi-dang-nhap-buoc-2"
    );
    assert_eq!(task_slug("   ***   "), "viec-moi");
    assert_eq!(task_slug("Ｆｕｌｌ ｗｉｄｔｈ"), "full-width");
    assert_eq!(
        agent_name("claude", "một hai ba bốn năm sáu bảy tám chín"),
        "claude-mot-hai-ba-bon-nam-sau-ba"
    );
    assert_eq!(
        agent_name("pi", "abcdefghijklmnopqrstuvwxyz12 x"),
        "pi-abcdefghijklmnopqrstuvwxyz12"
    );
    assert_eq!(
        agent_name("codex", "abcdefghij klmnopqrst uvwxyz-"),
        "codex-abcdefghij-klmnopqrst-uvwx"
    );
}

#[test]
fn slugs_should_fold_compatibility_forms_as_node_nfkd_does() {
    // Expected values printed by Node's taskSlug / agentName (String.prototype.normalize('NFKD')).
    let cases = [
        ("\u{FB01}x bug", "fix-bug", "claude-fix-bug"),
        ("2\u{B2}", "22", "claude-22"),
        ("\u{BD} cup", "1-2-cup", "claude-1-2-cup"),
        ("Brand\u{2122} name", "brandtm-name", "claude-brandtm-name"),
        ("\u{AA}\u{BA}", "ao", "claude-ao"),
        ("\u{130}stanbul", "istanbul", "claude-istanbul"),
        ("\u{1C4}ung", "dzung", "claude-dzung"),
        (
            "\u{2163} \u{2460} \u{210C}ello",
            "iv-1-hello",
            "claude-iv-1-hello",
        ),
        (
            "Stra\u{DF}e \u{C6}sir \u{F8}l",
            "stra-e-sir-l",
            "claude-stra-e-sir-l",
        ),
        (
            "\u{132}sselmeer \u{13F}l \u{149}n",
            "ijsselmeer-l-l-nn",
            "claude-ijsselmeer-l-l-nn",
        ),
    ];
    for (task, slug, name) in cases {
        assert_eq!(task_slug(task), slug, "taskSlug({task:?})");
        assert_eq!(agent_name("claude", task), name, "agentName({task:?})");
    }
}

fn comment_tree() -> Vec<TreeNode> {
    vec![
        node("checkout", "c1", "C:/repo"),
        node("session", "s1", "C:/repo")
            .with_text("parentId", "c1")
            .with_text("sessionId", "board-1")
            .with_text("agentKind", "board"),
        node("session", "s2", "C:/repo")
            .with_text("parentId", "c1")
            .with_text("sessionId", "ledger-1")
            .with_text("state", "Ended"),
    ]
}

fn comment(session: &str, line: f64) -> Value {
    json!({ "checkout": "c:\\repo", "receivingSessionId": session, "file": "a.ts", "line": line, "snippet": "x", "content": " fix it " })
}

#[test]
fn a_comment_should_go_only_to_a_live_session_of_that_checkout() {
    let delivery = plan_comment(&comment("board-1", 3.0), &comment_tree()).unwrap();
    assert!(delivery.board);
    assert_eq!(
        delivery.text,
        "[Nhận xét trên diff] a.ts:3\nx\nNhận xét: fix it"
    );
    let ended = plan_comment(&comment("ledger-1", 3.0), &comment_tree()).unwrap_err();
    assert_eq!(
        user(ended),
        "Phiên nhận xét không còn gắn với worktree này."
    );
    let bad_line = plan_comment(&comment("board-1", 1.5), &comment_tree()).unwrap_err();
    assert_eq!(user(bad_line), "Nội dung nhận xét không hợp lệ.");
}

fn store(home: &TempDir) -> ProjectStore {
    ProjectStore::new(ProjectStoreOptions::for_home(home.path()))
}

#[tokio::test]
async fn node_commands_should_map_onto_the_store_as_node_does() {
    let home = TempDir::new("commands");
    let store = store(&home);
    let folder = home.join(&["work"]);
    std::fs::create_dir_all(&folder).unwrap();
    let project = commands::create(
        &store,
        &json!({ "kind": "project", "name": "P", "path": folder }),
    )
    .await
    .unwrap();
    let missing = commands::create(&store, &json!({ "kind": "group", "name": "G" }))
        .await
        .unwrap_err();
    assert_eq!(user(missing), "Chọn Project hoặc nhóm đích.");
    let group = commands::create(
        &store,
        &json!({ "kind": "group", "name": "G", "parentId": project }),
    )
    .await
    .unwrap();
    let gone = commands::create(
        &store,
        &json!({ "kind": "project", "name": "Q", "path": home.join(&["nope"]) }),
    )
    .await;
    assert_eq!(user(gone.unwrap_err()), "Không tìm thấy thư mục này.");
    let state = store.load().await.unwrap();
    assert_eq!(
        state.projects.len(),
        1,
        "a failed folder leaves no empty Project"
    );
    assert_eq!(state.projects[0].children.len(), 2);
    commands::update(&store, &json!({ "nodeId": group, "name": "G2" }))
        .await
        .unwrap();
    let unknown = commands::delete(&store, &json!({ "nodeId": "ghost" }))
        .await
        .unwrap_err();
    assert_eq!(user(unknown), "Không tìm thấy nút cần xóa.");
    commands::delete(&store, &json!({ "nodeId": group }))
        .await
        .unwrap();
    assert_eq!(store.load().await.unwrap().projects[0].children.len(), 1);
}

/// A Project `p1` holding the folder `f1` at `folder`.
fn settings_tree(folder: &str) -> Vec<TreeNode> {
    vec![
        node("project", "p1", ""),
        node("folder", "f1", folder).with_text("parentId", "p1"),
    ]
}

fn squad(max_parallel: i64) -> Value {
    json!({
        "maxParallel": max_parallel, "maxSquadSessions": 4, "minFreeRamGb": 2, "autoJudge": true,
        "compactSquad": false, "autoApproveNext": false, "engineLeader": "omp", "engineJudge": "omp",
        "engineWorker": "omp", "claudeModelLeader": "opus", "claudeModelJudge": "sonnet",
        "maxClaudeRuns": 2, "maxAgyRuns": 2, "claudeMaxTurns": 50, "claudeMaxBudgetUsd": 5,
        "claudePermission": "auto", "claudeAllowedTools": [], "claudeWorkerMcp": [],
    })
}

#[tokio::test]
async fn settings_should_layer_folder_over_project_over_global_and_reach_open_folders() {
    let home = TempDir::new("settings");
    let file = SettingsFile::for_home(home.path());
    let folder = home.join(&["work"]);
    let nodes = settings_tree(&folder);
    let set = |scope: &str, field: &str| json!({ "nodeId": "f1", "scope": scope, "field": field });
    change(
        &file,
        &nodes,
        &set("project", "maxParallel"),
        &[],
        Change::Set(&json!(6)),
    )
    .await
    .unwrap();
    change(
        &file,
        &nodes,
        &set("folder", "maxClaudeRuns"),
        &[],
        Change::Set(&json!(3)),
    )
    .await
    .unwrap();
    let bad = change(
        &file,
        &nodes,
        &set("folder", "maxClaudeRuns"),
        &[],
        Change::Set(&json!(9)),
    )
    .await;
    assert_eq!(user(bad.unwrap_err()), "Giá trị cài đặt không hợp lệ.");
    let resolved = resolve(&file, &nodes, Some(&json!("f1")), &[])
        .await
        .unwrap();
    assert_eq!(
        (
            resolved.values["maxParallel"].clone(),
            resolved.sources["maxParallel"].clone()
        ),
        (json!(6), json!("project"))
    );
    assert_eq!(resolved.sources["maxClaudeRuns"], "folder");
    assert_eq!(
        (
            resolved.values["engineLeader"].clone(),
            resolved.sources["engineLeader"].clone()
        ),
        (json!("omp"), json!("global"))
    );
    assert!(resolved.values.get("maxPerRepo").is_none());
    let ports = FakePorts {
        folders: vec![FolderSettings {
            folder: folder.clone(),
            settings: squad(12),
        }],
        ..FakePorts::default()
    };
    apply_effective(&file, &nodes, &ports).await.unwrap();
    let applied = ports.applied.lock().unwrap().clone();
    assert_eq!(applied.len(), 1);
    assert_eq!(
        (
            applied[0].1["maxParallel"].clone(),
            applied[0].1["maxClaudeRuns"].clone()
        ),
        (json!(6), json!(3))
    );
    change(
        &file,
        &nodes,
        &set("folder", "maxClaudeRuns"),
        &[],
        Change::Clear,
    )
    .await
    .unwrap();
    let layers = file.load().await.unwrap();
    assert_eq!(layers.folder_overrides[&paths::resolve(&folder)], json!({}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_settings_changes_should_all_be_kept() {
    let home = TempDir::new("settings-race");
    let file = std::sync::Arc::new(SettingsFile::for_home(home.path()));
    let nodes = std::sync::Arc::new(settings_tree(&home.join(&["work"])));
    let fields = [
        ("maxParallel", json!(6)),
        ("maxClaudeRuns", json!(3)),
        ("maxAgyRuns", json!(2)),
        ("engineWorker", json!("claude")),
    ];
    let mut tasks = Vec::new();
    for _ in 0..5 {
        for (field, value) in fields.clone() {
            let (file, nodes) = (std::sync::Arc::clone(&file), std::sync::Arc::clone(&nodes));
            tasks.push(tokio::spawn(async move {
                let msg = json!({ "nodeId": "f1", "scope": "folder", "field": field });
                change(&file, &nodes, &msg, &[], Change::Set(&value)).await
            }));
        }
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    let layers = file.load().await.unwrap();
    let folder = &layers.folder_overrides[&paths::resolve(&home.join(&["work"]))];
    for (field, value) in fields {
        assert_eq!(folder[field], value, "{field} was lost");
    }
}

#[tokio::test]
async fn an_unreadable_settings_file_should_be_moved_aside() {
    let home = TempDir::new("settings-corrupt");
    let dir = home.path().join(".pixel-agents");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project-settings.json"), "{ not json").unwrap();
    let file = SettingsFile::for_home(home.path());
    assert_eq!(file.load().await.unwrap(), Layers::default());
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("project-settings.corrupt-")),
        "{names:?}"
    );
    assert!(!names.contains(&"project-settings.json".to_owned()));
}

#[tokio::test]
async fn an_image_should_be_kept_under_a_board_chosen_name_and_old_ones_pruned() {
    let home = TempDir::new("image");
    let dir = home.path().join("attachments");
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("20200101000000-0123abcd.png");
    std::fs::write(&old, b"old").unwrap();
    let week_ago = SystemTime::now() - Duration::from_hours(8 * 24);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(week_ago)
        .unwrap();
    let keep = dir.join("notes.txt");
    std::fs::write(&keep, b"mine").unwrap();
    let msg = json!({ "mediaType": "image/png", "dataBase64": "aGVsbG8=" });
    let saved = save_prompt_image(&msg, &dir).await.unwrap();
    assert_eq!(std::fs::read(&saved).unwrap(), b"hello");
    let name = saved.file_name().unwrap().to_string_lossy().into_owned();
    let extension = std::path::Path::new(&name).extension();
    assert!(
        name.len() == 27 && extension.is_some_and(|ext| ext == "png"),
        "{name}"
    );
    assert!(!old.exists() && keep.exists());
    let gif = json!({ "mediaType": "image/bmp", "dataBase64": "aGVsbG8=" });
    assert_eq!(
        user(save_prompt_image(&gif, &dir).await.unwrap_err()),
        "Chỉ nhận ảnh PNG, JPEG, GIF hoặc WebP."
    );
    let junk = json!({ "mediaType": "image/png", "dataBase64": "@@@" });
    assert_eq!(
        user(save_prompt_image(&junk, &dir).await.unwrap_err()),
        "Dữ liệu ảnh không hợp lệ."
    );
}
