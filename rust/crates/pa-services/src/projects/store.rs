//! Port of `server/src/projects/projectStore.ts`: how the user arranges Projects,
//! groups and folders, kept in `<home>/.pixel-agents/projects.json` in Node's
//! exact format (same keys in the same order, two-space indent, written to
//! `projects.json.tmp`, synced, then renamed over the file, as `DurableJsonFile`
//! does), so Node and Rust read what the other wrote.
//!
//! Scope: one store per host process (a field of the slice's state, never a
//! static). Every load and change runs under one async mutex, so writes land one
//! after another; no synchronous lock is held across an `.await`. `snapshot` is
//! synchronous and reads the last committed state. A change's commit (the save, then
//! the state in memory) runs on its own task holding that mutex, so a caller aborted
//! mid-write (`close_generation`) never leaves the file ahead of the memory.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};
use serde_json::Value;

use crate::fleet::hub::random_uuid;
use crate::ledger::text::{iso_time, js_len, now_ms};

use super::config::{self, FolderNames, LAYOUT_FILE_DIR};
use super::error::ProjectError;
use super::paths;
use super::text::js_trim;

const DEFAULT_COLOR: &str = "var(--company-project-0)";
const DEFAULT_PROJECT_NAME: &str = "Mặc định";
/// `PROJECT_FILE_NAME`.
pub(crate) const PROJECT_FILE_NAME: &str = "projects.json";
const NAME_MAX_LENGTH: usize = 120;
const NAME_REFUSAL: &str = "Tên không được để trống và tối đa 120 ký tự.";

/// A node under a Project: a folder on disk, or a group that only arranges.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ProjectNode {
    Folder {
        id: String,
        path: String,
        name: String,
    },
    Group {
        id: String,
        name: String,
        children: Vec<ProjectNode>,
    },
}

impl ProjectNode {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Folder { id, .. } | Self::Group { id, .. } => id,
        }
    }

    fn is_group(&self) -> bool {
        matches!(self, Self::Group { .. })
    }
}

impl Serialize for ProjectNode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(4))?;
        match self {
            Self::Folder { id, path, name } => {
                map.serialize_entry("id", id)?;
                map.serialize_entry("type", "folder")?;
                map.serialize_entry("path", path)?;
                map.serialize_entry("name", name)?;
            }
            Self::Group { id, name, children } => {
                map.serialize_entry("id", id)?;
                map.serialize_entry("type", "group")?;
                map.serialize_entry("name", name)?;
                map.serialize_entry("children", children)?;
            }
        }
        map.end()
    }
}

/// One Project; `order` is a JSON number (a file may hold a fraction until the next change).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Project {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) color: String,
    pub(crate) order: f64,
    pub(crate) children: Vec<ProjectNode>,
}

impl Serialize for Project {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(5))?;
        map.serialize_entry("id", &self.id)?;
        map.serialize_entry("name", &self.name)?;
        map.serialize_entry("color", &self.color)?;
        map.serialize_entry("order", &js_number(self.order))?;
        map.serialize_entry("children", &self.children)?;
        map.end()
    }
}

/// A number as `JSON.stringify` writes it: whole numbers without a fraction.
fn js_number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole and within the safe integer range"
        )]
        return Value::from(value as i64);
    }
    Value::from(value)
}

/// `ProjectState` (`version` is always 1).
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ProjectState {
    pub(crate) projects: Vec<Project>,
}

impl Serialize for ProjectState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("version", &1)?;
        map.serialize_entry("projects", &self.projects)?;
        map.end()
    }
}

fn text_field<'a>(object: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

/// `parseNode`.
fn parse_node(value: &Value) -> Option<ProjectNode> {
    let node = value.as_object()?;
    let id = text_field(node, "id")?.to_owned();
    let name = text_field(node, "name")?.to_owned();
    match text_field(node, "type") {
        Some("folder") => {
            let path = text_field(node, "path")?.to_owned();
            Some(ProjectNode::Folder { id, path, name })
        }
        Some("group") => {
            let children = node.get("children")?.as_array()?;
            let children = children
                .iter()
                .map(parse_node)
                .collect::<Option<Vec<_>>>()?;
            Some(ProjectNode::Group { id, name, children })
        }
        _ => None,
    }
}

/// `parseProject`.
fn parse_project(value: &Value) -> Option<Project> {
    let project = value.as_object()?;
    let children = project.get("children")?.as_array()?;
    Some(Project {
        id: text_field(project, "id")?.to_owned(),
        name: text_field(project, "name")?.to_owned(),
        color: text_field(project, "color")?.to_owned(),
        order: project.get("order")?.as_f64()?,
        children: children
            .iter()
            .map(parse_node)
            .collect::<Option<Vec<_>>>()?,
    })
}

/// What a read of the file gave (`parsedState`).
enum Parsed {
    Missing,
    Corrupt,
    Projects(Vec<Project>),
}

fn parse_state(raw: Option<&Value>) -> Parsed {
    let Some(raw) = raw else {
        return Parsed::Corrupt;
    };
    if raw.is_null() {
        return Parsed::Missing;
    }
    let Some(state) = raw.as_object() else {
        return Parsed::Corrupt;
    };
    let version_one = state.get("version").and_then(Value::as_f64) == Some(1.0);
    let Some(projects) = state
        .get("projects")
        .and_then(Value::as_array)
        .filter(|_| version_one)
    else {
        return Parsed::Corrupt;
    };
    let Some(mut projects) = projects
        .iter()
        .map(parse_project)
        .collect::<Option<Vec<_>>>()
    else {
        return Parsed::Corrupt;
    };
    projects.sort_by(|a, b| {
        a.order
            .partial_cmp(&b.order)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Parsed::Projects(projects)
}

/// `DurableJsonFile` for `projects.json`.
struct DurableJsonFile {
    directory: PathBuf,
    file_name: String,
}

impl DurableJsonFile {
    fn path(&self) -> PathBuf {
        self.directory.join(&self.file_name)
    }

    /// Reads the file; one that cannot be used is moved aside under a dated name first.
    async fn load(&self) -> Result<Parsed, ProjectError> {
        let bytes = match tokio::fs::read(self.path()).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Parsed::Missing);
            }
            Err(error) => return Err(error.into()),
        };
        let raw = serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)).ok();
        let parsed = parse_state(raw.as_ref());
        if matches!(parsed, Parsed::Corrupt) {
            let stamp = iso_time(now_ms()).replace([':', '.'], "-");
            let base = self
                .file_name
                .strip_suffix(".json")
                .unwrap_or(&self.file_name);
            let aside = self.directory.join(format!("{base}.corrupt-{stamp}.json"));
            tokio::fs::rename(self.path(), aside).await?;
        }
        Ok(parsed)
    }

    /// Replaces the file; resolves once the new content is on disk.
    async fn save(&self, state: &ProjectState) -> Result<(), ProjectError> {
        use tokio::io::AsyncWriteExt;
        let text = serde_json::to_string_pretty(state)
            .map_err(|error| ProjectError::Plain(error.to_string()))?;
        tokio::fs::create_dir_all(&self.directory).await?;
        let tmp = self.directory.join(format!("{}.tmp", self.file_name));
        let mut handle = tokio::fs::File::create(&tmp).await?;
        handle.write_all(text.as_bytes()).await?;
        handle.sync_all().await?;
        drop(handle);
        tokio::fs::rename(&tmp, self.path()).await?;
        Ok(())
    }
}

type RecentFolders = Box<dyn Fn() -> Vec<String> + Send + Sync>;
type FolderNamesSource = Box<dyn Fn() -> FolderNames + Send + Sync>;

/// Where the store keeps its file and where it reads the folders it migrates.
pub(crate) struct ProjectStoreOptions {
    pub(crate) file_path: PathBuf,
    pub(crate) recent_folders: RecentFolders,
    pub(crate) folder_names: FolderNamesSource,
}

impl ProjectStoreOptions {
    /// Node's defaults under `home`: `.pixel-agents/projects.json`, and the recent
    /// folders and display names of `.pixel-agents/config.json`.
    pub(crate) fn for_home(home: &Path) -> Self {
        let (recent_home, names_home) = (home.to_path_buf(), home.to_path_buf());
        Self {
            file_path: home.join(LAYOUT_FILE_DIR).join(PROJECT_FILE_NAME),
            recent_folders: Box::new(move || config::read_recent_company_workspaces(&recent_home)),
            folder_names: Box::new(move || config::read_company_folder_names(&names_home)),
        }
    }
}

struct Inner {
    projects: Vec<Project>,
    loaded: bool,
}

/// `ProjectStore`.
pub(crate) struct ProjectStore {
    file: Arc<DurableJsonFile>,
    recent_folders: RecentFolders,
    folder_names: FolderNamesSource,
    inner: Arc<tokio::sync::Mutex<Inner>>,
    committed: Arc<Mutex<ProjectState>>,
}

/// Index path of a list of nodes: a project, then the groups down to the list's owner.
type ListAt = (usize, Vec<usize>);

fn required_name(name: &str) -> Result<String, ProjectError> {
    let value = js_trim(name);
    if value.is_empty() || js_len(value) > NAME_MAX_LENGTH {
        return Err(ProjectError::plain(NAME_REFUSAL));
    }
    Ok(value.to_owned())
}

/// `Math.max(0, Math.min(index, length))` as a `splice` position.
fn splice_index(index: Option<f64>, length: usize) -> usize {
    let Some(index) = index else {
        return length;
    };
    // Math.min/Math.max carry NaN through, and splice reads NaN as 0.
    if index.is_nan() {
        return 0;
    }
    #[expect(clippy::cast_precision_loss, reason = "node lists are far below 2^52")]
    let clamped = index.min(length as f64).max(0.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=length"
    )]
    let position = clamped.trunc() as usize;
    position
}

/// Pre-order index path of the first node matching `found` (`walk`).
fn find_path(nodes: &[ProjectNode], found: &impl Fn(&ProjectNode) -> bool) -> Option<Vec<usize>> {
    for (index, node) in nodes.iter().enumerate() {
        if found(node) {
            return Some(vec![index]);
        }
        if let ProjectNode::Group { children, .. } = node
            && let Some(mut path) = find_path(children, found)
        {
            path.insert(0, index);
            return Some(path);
        }
    }
    None
}

fn list_mut<'a>(
    projects: &'a mut [Project],
    (project, path): &ListAt,
) -> Option<&'a mut Vec<ProjectNode>> {
    let mut list = &mut projects.get_mut(*project)?.children;
    for index in path {
        match list.get_mut(*index)? {
            ProjectNode::Group { children, .. } => list = children,
            ProjectNode::Folder { .. } => return None,
        }
    }
    Some(list)
}

fn node_at<'a>(projects: &'a [Project], (project, path): &ListAt) -> Option<&'a ProjectNode> {
    let (target, groups) = path.split_last()?;
    let mut list = &projects.get(*project)?.children;
    for index in groups {
        match list.get(*index)? {
            ProjectNode::Group { children, .. } => list = children,
            ProjectNode::Folder { .. } => return None,
        }
    }
    list.get(*target)
}

/// `findParentList`: where the list holding `node_id` is.
fn find_parent_list(projects: &[Project], node_id: &str) -> Option<ListAt> {
    for (index, project) in projects.iter().enumerate() {
        if project.children.iter().any(|node| node.id() == node_id) {
            return Some((index, Vec::new()));
        }
        let holds = |node: &ProjectNode| match node {
            ProjectNode::Group { children, .. } => {
                children.iter().any(|child| child.id() == node_id)
            }
            ProjectNode::Folder { .. } => false,
        };
        if let Some(path) = find_path(&project.children, &holds) {
            return Some((index, path));
        }
    }
    None
}

fn kind_label(group: bool) -> &'static str {
    if group { "nhóm" } else { "thư mục" }
}

/// `requireNode`: the node with this id and type (the last Project holding it wins, as in Node).
fn require_node(projects: &[Project], node_id: &str, group: bool) -> Result<ListAt, ProjectError> {
    let mut found = None;
    for (index, project) in projects.iter().enumerate() {
        if let Some(path) = find_path(&project.children, &|node: &ProjectNode| {
            node.id() == node_id
        }) {
            found = Some((index, path));
        }
    }
    let matches = found
        .as_ref()
        .and_then(|at| node_at(projects, at))
        .is_some_and(|node| node.is_group() == group);
    match found {
        Some(at) if matches => Ok(at),
        _ => Err(ProjectError::Plain(format!(
            "Không tìm thấy {}.",
            kind_label(group)
        ))),
    }
}

fn require_project(projects: &[Project], project_id: &str) -> Result<usize, ProjectError> {
    projects
        .iter()
        .position(|project| project.id == project_id)
        .ok_or_else(|| ProjectError::plain("Không tìm thấy Project."))
}

/// `targetChildren`: the list a new or moved node goes into.
fn target_children(
    projects: &[Project],
    project_id: &str,
    group_id: Option<&str>,
) -> Result<ListAt, ProjectError> {
    let project = require_project(projects, project_id)?;
    let Some(group_id) = group_id else {
        return Ok((project, Vec::new()));
    };
    let group = require_node(projects, group_id, true)?;
    if find_path(&projects[project].children, &|node: &ProjectNode| {
        node.id() == group_id
    })
    .is_none()
    {
        return Err(ProjectError::plain(
            "Nhóm đích không thuộc Project đã chọn.",
        ));
    }
    Ok(group)
}

fn walk_any(nodes: &[ProjectNode], found: &impl Fn(&ProjectNode) -> bool) -> bool {
    find_path(nodes, found).is_some()
}

fn missing_list() -> ProjectError {
    ProjectError::plain("Không tìm thấy nút.")
}

/// Makes `projects` the state `snapshot` answers.
fn publish(committed: &Mutex<ProjectState>, projects: &[Project]) {
    *committed.lock().unwrap_or_else(PoisonError::into_inner) = ProjectState {
        projects: projects.to_vec(),
    };
}

impl ProjectStore {
    pub(crate) fn new(options: ProjectStoreOptions) -> Self {
        let directory = options.file_path.parent().map_or_default(Path::to_path_buf);
        let file_name = options.file_path.file_name().map_or_else(
            || PROJECT_FILE_NAME.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        Self {
            file: Arc::new(DurableJsonFile {
                directory,
                file_name,
            }),
            recent_folders: options.recent_folders,
            folder_names: options.folder_names,
            inner: Arc::new(tokio::sync::Mutex::new(Inner {
                projects: Vec::new(),
                loaded: false,
            })),
            committed: Arc::new(Mutex::new(ProjectState::default())),
        }
    }

    /// Reads the file once (migrating the recent folders when there is none) and
    /// answers the state.
    pub(crate) async fn load(&self) -> Result<ProjectState, ProjectError> {
        let mut inner = self.inner.lock().await;
        self.ensure_loaded(&mut inner).await?;
        Ok(self.snapshot())
    }

    /// The last committed state.
    pub(crate) fn snapshot(&self) -> ProjectState {
        self.committed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    async fn ensure_loaded(&self, inner: &mut Inner) -> Result<(), ProjectError> {
        if inner.loaded {
            return Ok(());
        }
        let projects = match self.file.load().await? {
            Parsed::Projects(projects) => projects,
            Parsed::Corrupt => Vec::new(),
            Parsed::Missing => {
                let migrated = self.migrate_recent_folders().await;
                self.file
                    .save(&ProjectState {
                        projects: migrated.clone(),
                    })
                    .await?;
                migrated
            }
        };
        inner.projects = projects;
        inner.loaded = true;
        publish(&self.committed, &inner.projects);
        Ok(())
    }

    /// `change`: runs `operation` on a copy, re-numbers the Projects, saves, then commits.
    async fn change<T>(
        &self,
        operation: impl FnOnce(&mut Vec<Project>) -> Result<T, ProjectError>,
    ) -> Result<T, ProjectError> {
        let mut inner = Arc::clone(&self.inner).lock_owned().await;
        self.ensure_loaded(&mut inner).await?;
        let mut next = inner.projects.clone();
        let result = operation(&mut next)?;
        self.commit(inner, next).await?;
        Ok(result)
    }

    /// Saves `next`, then makes it the state in memory, on a task of its own that keeps the
    /// store's mutex: dropping this future (an aborted request) never splits the two.
    async fn commit(
        &self,
        mut inner: tokio::sync::OwnedMutexGuard<Inner>,
        mut next: Vec<Project>,
    ) -> Result<(), ProjectError> {
        for (order, project) in next.iter_mut().enumerate() {
            #[expect(
                clippy::cast_precision_loss,
                reason = "project counts are far below 2^52"
            )]
            let order = order as f64;
            project.order = order;
        }
        let file = Arc::clone(&self.file);
        let committed = Arc::clone(&self.committed);
        tokio::spawn(async move {
            file.save(&ProjectState {
                projects: next.clone(),
            })
            .await?;
            inner.projects = next;
            publish(&committed, &inner.projects);
            Ok(())
        })
        .await
        .map_err(|error| ProjectError::Plain(format!("projects.json commit: {error}")))?
    }

    pub(crate) async fn create_project(
        &self,
        name: &str,
        color: Option<&str>,
    ) -> Result<Project, ProjectError> {
        self.change(|projects| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "project counts are far below 2^52"
            )]
            let order = projects.len() as f64;
            let project = Project {
                id: random_uuid(),
                name: required_name(name)?,
                color: color.unwrap_or(DEFAULT_COLOR).to_owned(),
                order,
                children: Vec::new(),
            };
            projects.push(project.clone());
            Ok(project)
        })
        .await
    }

    pub(crate) async fn rename_project(
        &self,
        project_id: &str,
        name: &str,
    ) -> Result<Project, ProjectError> {
        self.change(|projects| {
            let index = require_project(projects, project_id)?;
            projects[index].name = required_name(name)?;
            Ok(projects[index].clone())
        })
        .await
    }

    pub(crate) async fn move_project(
        &self,
        project_id: &str,
        index: f64,
    ) -> Result<(), ProjectError> {
        self.change(|projects| {
            let source = projects
                .iter()
                .position(|project| project.id == project_id)
                .ok_or_else(|| ProjectError::plain("Không tìm thấy Project cần di chuyển."))?;
            let project = projects.remove(source);
            let target = splice_index(Some(index), projects.len());
            projects.insert(target, project);
            Ok(())
        })
        .await
    }

    pub(crate) async fn delete_project(&self, project_id: &str) -> Result<(), ProjectError> {
        self.change(|projects| {
            let index = require_project(projects, project_id)?;
            projects.remove(index);
            Ok(())
        })
        .await
    }

    /// Adds a folder; its refusals are user errors that reach the user as they are.
    pub(crate) async fn add_folder(
        &self,
        project_id: &str,
        folder_path: &str,
        parent_group_id: Option<&str>,
    ) -> Result<ProjectNode, ProjectError> {
        let mut inner = Arc::clone(&self.inner).lock_owned().await;
        self.ensure_loaded(&mut inner).await?;
        let canonical = paths::canonicalize(folder_path).await;
        let metadata =
            tokio::fs::metadata(&canonical)
                .await
                .map_err(|error| match error.kind() {
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
                        ProjectError::user("Không tìm thấy thư mục này.")
                    }
                    _ => error.into(),
                })?;
        if !metadata.is_dir() {
            return Err(ProjectError::user("Đường dẫn phải là thư mục."));
        }
        if folder_path_exists(&inner.projects, &canonical) {
            return Err(ProjectError::user("Thư mục này đã có trong cây Project."));
        }
        let node = self.folder_node(canonical);
        let mut next = inner.projects.clone();
        let target = target_children(&next, project_id, parent_group_id)?;
        list_mut(&mut next, &target)
            .ok_or_else(missing_list)?
            .push(node.clone());
        self.commit(inner, next).await?;
        Ok(node)
    }

    fn folder_node(&self, canonical: String) -> ProjectNode {
        let name = config::company_folder_name_for(&(self.folder_names)(), &canonical)
            .unwrap_or_else(|| default_folder_name(&canonical));
        ProjectNode::Folder {
            id: random_uuid(),
            path: canonical,
            name,
        }
    }

    pub(crate) async fn remove_folder(&self, node_id: &str) -> Result<(), ProjectError> {
        self.remove_node(node_id, false).await
    }

    pub(crate) async fn create_group(
        &self,
        project_id: &str,
        name: &str,
        parent_group_id: Option<&str>,
    ) -> Result<ProjectNode, ProjectError> {
        self.change(|projects| {
            let group = ProjectNode::Group {
                id: random_uuid(),
                name: required_name(name)?,
                children: Vec::new(),
            };
            let target = target_children(projects, project_id, parent_group_id)?;
            list_mut(projects, &target)
                .ok_or_else(missing_list)?
                .push(group.clone());
            Ok(group)
        })
        .await
    }

    pub(crate) async fn rename_group(
        &self,
        group_id: &str,
        name: &str,
    ) -> Result<ProjectNode, ProjectError> {
        self.change(|projects| {
            let at = require_node(projects, group_id, true)?;
            let new_name = required_name(name)?;
            let (target, groups) = at.1.split_last().ok_or_else(missing_list)?;
            let siblings = list_mut(projects, &(at.0, groups.to_vec())).ok_or_else(missing_list)?;
            let node = siblings.get_mut(*target).ok_or_else(missing_list)?;
            if let ProjectNode::Group { name, .. } = node {
                *name = new_name;
            }
            Ok(node.clone())
        })
        .await
    }

    /// Sets a folder's display name; its path stays.
    pub(crate) async fn rename_folder(
        &self,
        folder_id: &str,
        name: &str,
    ) -> Result<(), ProjectError> {
        self.change(|projects| {
            require_node(projects, folder_id, false)?;
            let not_found = || ProjectError::plain("Không tìm thấy thư mục.");
            let siblings = find_parent_list(projects, folder_id).ok_or_else(not_found)?;
            let list = list_mut(projects, &siblings).ok_or_else(not_found)?;
            let node = list
                .iter_mut()
                .find(|node| node.id() == folder_id)
                .ok_or_else(not_found)?;
            let new_name = required_name(name)?;
            if let ProjectNode::Folder { name, .. } = node {
                *name = new_name;
            }
            Ok(())
        })
        .await
    }

    pub(crate) async fn delete_group(&self, group_id: &str) -> Result<(), ProjectError> {
        self.remove_node(group_id, true).await
    }

    pub(crate) async fn move_node(
        &self,
        node_id: &str,
        target_project_id: &str,
        target_group_id: Option<&str>,
        index: Option<f64>,
    ) -> Result<(), ProjectError> {
        self.change(|projects| {
            let not_found = || ProjectError::plain("Không tìm thấy nút cần di chuyển.");
            let source = find_parent_list(projects, node_id).ok_or_else(not_found)?;
            let list = list_mut(projects, &source).ok_or_else(not_found)?;
            let position = list
                .iter()
                .position(|node| node.id() == node_id)
                .ok_or_else(not_found)?;
            let node = list.remove(position);
            if let (true, Some(target)) = (node.is_group(), target_group_id)
                && walk_any(std::slice::from_ref(&node), &|candidate: &ProjectNode| {
                    candidate.id() == target
                })
            {
                return Err(ProjectError::plain(
                    "Không thể di chuyển nhóm vào chính nó hoặc nhóm con.",
                ));
            }
            let target = target_children(projects, target_project_id, target_group_id)?;
            let list = list_mut(projects, &target).ok_or_else(missing_list)?;
            let at = splice_index(index, list.len());
            list.insert(at, node);
            Ok(())
        })
        .await
    }

    async fn remove_node(&self, node_id: &str, group: bool) -> Result<(), ProjectError> {
        self.change(|projects| {
            let not_found =
                || ProjectError::Plain(format!("Không tìm thấy {}.", kind_label(group)));
            let parent = find_parent_list(projects, node_id).ok_or_else(not_found)?;
            let list = list_mut(projects, &parent).ok_or_else(not_found)?;
            let index = list
                .iter()
                .position(|node| node.id() == node_id)
                .ok_or_else(not_found)?;
            if list[index].is_group() != group {
                return Err(not_found());
            }
            // A group is only an arrangement: deleting it lifts its children into
            // its place instead of dropping the folders they hold.
            if let ProjectNode::Group { children, .. } = list.remove(index) {
                list.splice(index..index, children);
            }
            Ok(())
        })
        .await
    }

    /// `migrateRecentFolders`: the folders opened lately, as one default Project.
    async fn migrate_recent_folders(&self) -> Vec<Project> {
        let mut children = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for recent in (self.recent_folders)() {
            let canonical = paths::canonicalize(&recent).await;
            let key = if cfg!(windows) {
                canonical.to_lowercase()
            } else {
                canonical.clone()
            };
            if !seen.insert(key) {
                continue;
            }
            if !tokio::fs::metadata(&canonical)
                .await
                .is_ok_and(|metadata| metadata.is_dir())
            {
                continue;
            }
            children.push(self.folder_node(canonical));
        }
        if children.is_empty() {
            return Vec::new();
        }
        vec![Project {
            id: random_uuid(),
            name: DEFAULT_PROJECT_NAME.to_owned(),
            color: DEFAULT_COLOR.to_owned(),
            order: 0.0,
            children,
        }]
    }
}

/// `DEFAULT_FOLDER_NAME`: the last path segment, else the whole path.
fn default_folder_name(path: &str) -> String {
    let base = paths::basename(path);
    if base.is_empty() {
        path.to_owned()
    } else {
        base.to_owned()
    }
}

/// `folderPathExists` (case-blind on Windows).
fn folder_path_exists(projects: &[Project], canonical: &str) -> bool {
    let fold = |path: &str| {
        if cfg!(windows) {
            path.to_lowercase()
        } else {
            path.to_owned()
        }
    };
    let needle = fold(canonical);
    projects.iter().any(|project| {
        walk_any(&project.children, &|node: &ProjectNode| {
            matches!(node, ProjectNode::Folder { path, .. } if fold(path) == needle)
        })
    })
}
