//! Ports of the `ProjectStore` cases of `server/__tests__/projects.test.ts`, plus
//! TC-PROJECTS-FILES-01: `projects.json` is read and written in Node's exact format.

use std::collections::HashMap;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use super::paths;
use super::store::{ProjectNode, ProjectStore, ProjectStoreOptions};
use super::test_support::TempDir;

fn options(
    root: &TempDir,
    recent: Vec<String>,
    names: HashMap<String, String>,
) -> ProjectStoreOptions {
    ProjectStoreOptions {
        file_path: root.path().join("projects.json"),
        recent_folders: Box::new(move || recent.clone()),
        folder_names: Box::new(move || names.clone()),
    }
}

fn store(root: &TempDir) -> ProjectStore {
    ProjectStore::new(options(root, Vec::new(), HashMap::new()))
}

fn real(path: &str) -> String {
    let real = std::fs::canonicalize(path).unwrap();
    let text = real.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

fn child_ids(nodes: &[ProjectNode]) -> Vec<String> {
    nodes.iter().map(|node| node.id().to_owned()).collect()
}

#[tokio::test]
async fn migrates_recent_folders_once_preserving_display_names_and_canonical_paths() {
    let root = TempDir::new("store-migrate");
    let folder = root.join(&["workspace"]);
    std::fs::create_dir(&folder).unwrap();
    let names = HashMap::from([(paths::to_path_key(&folder), "Tên workspace".to_owned())]);
    let first = ProjectStore::new(options(&root, vec![folder.clone()], names))
        .load()
        .await
        .unwrap();
    assert_eq!(first.projects.len(), 1);
    assert_eq!(first.projects[0].name, "Mặc định");
    match first.projects[0].children.as_slice() {
        [ProjectNode::Folder { name, path, .. }] => {
            assert_eq!(name, "Tên workspace");
            assert_eq!(path, &real(&folder));
        }
        other => panic!("unexpected children {other:?}"),
    }
    let reloaded = store(&root).load().await.unwrap();
    assert_eq!(reloaded, first);
}

#[tokio::test]
async fn creates_nests_moves_and_removes_nodes_and_refuses_a_group_into_its_descendant() {
    let root = TempDir::new("store-nodes");
    let folder_a = root.join(&["a"]);
    let folder_b = root.join(&["b"]);
    std::fs::create_dir(&folder_a).unwrap();
    std::fs::create_dir(&folder_b).unwrap();
    let store = store(&root);
    let alpha = store.create_project("Alpha", None).await.unwrap();
    let beta = store.create_project("Beta", None).await.unwrap();
    let outer = store.create_group(&alpha.id, "Outer", None).await.unwrap();
    let inner = store
        .create_group(&alpha.id, "Inner", Some(outer.id()))
        .await
        .unwrap();
    let folder = store
        .add_folder(&alpha.id, &folder_a, Some(inner.id()))
        .await
        .unwrap();

    let refused = store
        .move_node(outer.id(), &beta.id, Some(inner.id()), None)
        .await;
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .starts_with("Không thể di chuyển nhóm")
    );
    store
        .move_node(folder.id(), &beta.id, None, None)
        .await
        .unwrap();
    assert!(store.snapshot().projects[1].children.contains(&folder));

    store.rename_group(inner.id(), "Nested").await.unwrap();
    // A folder's display name changes; its path does not.
    store.rename_folder(folder.id(), "Backend").await.unwrap();
    let ProjectNode::Folder { id, path, .. } = &folder else {
        panic!("not a folder")
    };
    let renamed = ProjectNode::Folder {
        id: id.clone(),
        path: path.clone(),
        name: "Backend".to_owned(),
    };
    assert!(store.snapshot().projects[1].children.contains(&renamed));
    store
        .move_node(folder.id(), &alpha.id, Some(inner.id()), None)
        .await
        .unwrap();
    store.delete_group(outer.id()).await.unwrap();
    // Deleting a group keeps what it held: Inner (with its folder) moves up.
    assert_eq!(
        child_ids(&store.snapshot().projects[0].children),
        vec![inner.id().to_owned()]
    );
    store.remove_folder(folder.id()).await.unwrap();
    store.delete_group(inner.id()).await.unwrap();
    assert_eq!(store.snapshot().projects[0].children, Vec::new());
    let added = store.add_folder(&beta.id, &folder_b, None).await.unwrap();
    assert!(matches!(&added, ProjectNode::Folder { path, .. } if *path == real(&folder_b)));
    store
        .rename_project(&alpha.id, "Alpha renamed")
        .await
        .unwrap();
    store.move_project(&beta.id, 0.0).await.unwrap();
    let names: Vec<String> = store
        .snapshot()
        .projects
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(names, vec!["Beta", "Alpha renamed"]);
    store.delete_project(&alpha.id).await.unwrap();
    let ids: Vec<String> = store
        .snapshot()
        .projects
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(ids, vec![beta.id.clone()]);
}

#[tokio::test]
async fn add_folder_refusals_should_reach_the_user_as_they_are() {
    let root = TempDir::new("store-refuse");
    let folder = root.join(&["x"]);
    std::fs::create_dir(&folder).unwrap();
    let file = root.join(&["file.txt"]);
    std::fs::write(&file, "x").unwrap();
    let store = store(&root);
    let project = store.create_project("P", None).await.unwrap();
    let missing = store
        .add_folder(&project.id, &root.join(&["missing"]), None)
        .await;
    assert_eq!(
        missing.unwrap_err().user_message(),
        Some("Không tìm thấy thư mục này.")
    );
    let not_dir = store.add_folder(&project.id, &file, None).await;
    assert_eq!(
        not_dir.unwrap_err().user_message(),
        Some("Đường dẫn phải là thư mục.")
    );
    store.add_folder(&project.id, &folder, None).await.unwrap();
    let twice = store.add_folder(&project.id, &folder, None).await;
    assert_eq!(
        twice.unwrap_err().user_message(),
        Some("Thư mục này đã có trong cây Project.")
    );
    let blank = store.create_project("   ", None).await.unwrap_err();
    assert_eq!(blank.user_message(), None);
    assert_eq!(
        blank.to_string(),
        "Tên không được để trống và tối đa 120 ký tự."
    );
}

/// What Node's `JSON.stringify(state, null, 2)` writes for this tree.
fn node_written(folder: &str) -> String {
    let path = serde_json::to_string(folder).unwrap();
    format!(
        "{{\n  \"version\": 1,\n  \"projects\": [\n    {{\n      \"id\": \"p1\",\n      \"name\": \"Alpha\",\n      \"color\": \"var(--company-project-0)\",\n      \"order\": 0,\n      \"children\": [\n        {{\n          \"id\": \"g1\",\n          \"type\": \"group\",\n          \"name\": \"Nhóm\",\n          \"children\": [\n            {{\n              \"id\": \"f1\",\n              \"type\": \"folder\",\n              \"path\": {path},\n              \"name\": \"web\"\n            }}\n          ]\n        }}\n      ]\n    }},\n    {{\n      \"id\": \"p2\",\n      \"name\": \"Beta\",\n      \"color\": \"#123\",\n      \"order\": 1,\n      \"children\": []\n    }}\n  ]\n}}"
    )
}

#[tokio::test]
async fn tc_projects_files_01_reads_what_node_wrote_and_writes_what_node_writes() {
    let root = TempDir::new("store-files");
    let folder = root.join(&["web"]);
    let file = root.path().join("projects.json");
    // Node wrote the projects out of order (2.5 before 0): they load sorted.
    let written = node_written(&folder)
        .replace("\"order\": 0,", "\"order\": 2.5,")
        .replace("\"order\": 1,", "\"order\": 0,");
    std::fs::write(&file, &written).unwrap();
    let store = store(&root);
    let state = store.load().await.unwrap();
    let ids: Vec<&str> = state.projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["p2", "p1"]);
    assert!((state.projects[1].order - 2.5).abs() < f64::EPSILON);
    // A change re-numbers the projects as Node does and writes Node's bytes.
    store.move_project("p1", 0.0).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        node_written(&folder)
    );
    assert!(!root.path().join("projects.json.tmp").exists());
}

#[tokio::test]
async fn a_corrupt_file_should_be_moved_aside_and_read_as_empty() {
    let root = TempDir::new("store-corrupt");
    let file = root.path().join("projects.json");
    std::fs::write(&file, "{\"version\":2,\"projects\":[]}").unwrap();
    let state = store(&root).load().await.unwrap();
    assert_eq!(state.projects, Vec::new());
    assert!(!file.exists());
    let moved: Vec<String> = std::fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(moved.len(), 1);
    assert!(moved[0].starts_with("projects.corrupt-") && moved[0].ends_with("Z.json"));
}

#[tokio::test]
async fn concurrent_changes_should_all_land_one_after_another() {
    let root = TempDir::new("store-serial");
    let store = Arc::new(store(&root));
    let mut tasks = Vec::new();
    for index in 0..8 {
        let store = Arc::clone(&store);
        tasks.push(tokio::spawn(async move {
            store
                .create_project(&format!("P{index}"), None)
                .await
                .unwrap()
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    let reloaded = ProjectStore::new(options(&root, Vec::new(), HashMap::new()))
        .load()
        .await
        .unwrap();
    assert_eq!(reloaded.projects.len(), 8);
    let orders: Vec<f64> = reloaded.projects.iter().map(|p| p.order).collect();
    assert_eq!(orders, (0..8).map(f64::from).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_change_dropped_after_its_file_landed_should_still_commit_in_memory() {
    // close_generation aborts a request's task at any await, also once the rename is on disk.
    for attempt in 0..50 {
        let root = TempDir::new("store-abort");
        let store = store(&root);
        store.load().await.unwrap();
        let path = root.path().join("projects.json");
        let name = format!("Bỏ dở {attempt}");
        let mut change = Box::pin(store.create_project(&name, None));
        let landed = loop {
            // One poll at a time, so nothing runs between the rename and the drop below.
            let ready =
                std::future::poll_fn(|cx| Poll::Ready(change.as_mut().poll(cx).is_ready())).await;
            if ready {
                break false;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
            if std::fs::read_to_string(&path)
                .unwrap_or_default()
                .contains(&name)
            {
                break true;
            }
        };
        drop(change);
        if !landed {
            continue;
        }
        let state = store.load().await.unwrap();
        assert!(
            state.projects.iter().any(|project| project.name == name),
            "projects.json holds {name} but the store does not"
        );
        return;
    }
    panic!("no change was dropped between its rename and its commit");
}
