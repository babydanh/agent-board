//! The node commands of `handler.ts` (`projectNodeCreate/Update/Delete/Move`) mapped onto the
//! store exactly as Node maps them; each answers the node id it touched.

use serde_json::Value;

use super::error::ProjectError;
use super::replies::text;
use super::store::{ProjectNode, ProjectState, ProjectStore};

const PICK_TARGET: &str = "Chọn Project hoặc nhóm đích.";
const NO_TARGET: &str = "Không tìm thấy Project hoặc nhóm đích.";
const BAD_FOLDER: &str = "Đường dẫn thư mục không hợp lệ.";
const NO_RENAME_TARGET: &str = "Không tìm thấy mục cần đổi tên.";
const NO_DELETE_TARGET: &str = "Không tìm thấy nút cần xóa.";

/// Where a node goes: a Project, and a group in it.
struct Target {
    project_id: String,
    group_id: Option<String>,
}

/// A name the store checks; a missing one fails as Node's `name.trim()` would (a plain error).
fn name(msg: &Value) -> Result<&str, ProjectError> {
    text(msg, "name").ok_or_else(|| ProjectError::plain("name is not a string"))
}

/// `findNode`.
fn find_node<'a>(nodes: &'a [ProjectNode], node_id: &str) -> Option<&'a ProjectNode> {
    for node in nodes {
        if node.id() == node_id {
            return Some(node);
        }
        if let ProjectNode::Group { children, .. } = node
            && let Some(found) = find_node(children, node_id)
        {
            return Some(found);
        }
    }
    None
}

fn find_in_projects<'a>(state: &'a ProjectState, node_id: &str) -> Option<&'a ProjectNode> {
    state
        .projects
        .iter()
        .find_map(|project| find_node(&project.children, node_id))
}

/// `targetForParent`: a missing parent asks for one; a parent that is not a Project or group fails.
fn target_for_parent(state: &ProjectState, parent: Option<&Value>) -> Result<Target, ProjectError> {
    let parent = parent.ok_or_else(|| ProjectError::user(PICK_TARGET))?;
    let parent_id = parent
        .as_str()
        .ok_or_else(|| ProjectError::user(NO_TARGET))?;
    if let Some(project) = state.projects.iter().find(|p| p.id == parent_id) {
        return Ok(Target {
            project_id: project.id.clone(),
            group_id: None,
        });
    }
    for project in &state.projects {
        if let Some(ProjectNode::Group { id, .. }) = find_node(&project.children, parent_id) {
            return Ok(Target {
                project_id: project.id.clone(),
                group_id: Some(id.clone()),
            });
        }
    }
    Err(ProjectError::user(NO_TARGET))
}

/// `projectNodeCreate`: the new node's id.
pub(crate) async fn create(store: &ProjectStore, msg: &Value) -> Result<String, ProjectError> {
    if text(msg, "kind") == Some("project") {
        let project = store.create_project(name(msg)?, None).await?;
        // A project made from a picked folder holds that folder at once; a folder that cannot be added leaves no empty project.
        if let Some(path) = text(msg, "path")
            && let Err(error) = store.add_folder(&project.id, path, None).await
        {
            store.delete_project(&project.id).await?;
            return Err(error);
        }
        return Ok(project.id);
    }
    let target = target_for_parent(&store.load().await?, msg.get("parentId"))?;
    let group = target.group_id.as_deref();
    let node = if text(msg, "kind") == Some("folder") {
        let path = text(msg, "path")
            .filter(|path| !super::text::js_trim(path).is_empty())
            .ok_or_else(|| ProjectError::user(BAD_FOLDER))?;
        store.add_folder(&target.project_id, path, group).await?
    } else {
        store
            .create_group(&target.project_id, name(msg)?, group)
            .await?
    };
    Ok(node.id().to_owned())
}

/// `projectNodeUpdate`: renames a Project, group or folder.
pub(crate) async fn update(store: &ProjectStore, msg: &Value) -> Result<(), ProjectError> {
    let state = store.load().await?;
    let node_id = text(msg, "nodeId");
    if let Some(id) = node_id.filter(|id| state.projects.iter().any(|p| p.id == *id)) {
        store.rename_project(id, name(msg)?).await?;
        return Ok(());
    }
    match node_id.and_then(|id| find_in_projects(&state, id)) {
        Some(ProjectNode::Group { id, .. }) => store.rename_group(id, name(msg)?).await.map(drop),
        Some(ProjectNode::Folder { id, .. }) => store.rename_folder(id, name(msg)?).await,
        None => Err(ProjectError::user(NO_RENAME_TARGET)),
    }
}

/// `projectNodeDelete`.
pub(crate) async fn delete(store: &ProjectStore, msg: &Value) -> Result<(), ProjectError> {
    let state = store.load().await?;
    let node_id = text(msg, "nodeId");
    if let Some(id) = node_id.filter(|id| state.projects.iter().any(|p| p.id == *id)) {
        return store.delete_project(id).await;
    }
    match node_id.and_then(|id| find_in_projects(&state, id)) {
        Some(ProjectNode::Folder { id, .. }) => store.remove_folder(id).await,
        Some(ProjectNode::Group { id, .. }) => store.delete_group(id).await,
        None => Err(ProjectError::user(NO_DELETE_TARGET)),
    }
}

/// `request.index` when it is a number.
fn index(msg: &Value) -> Option<f64> {
    msg.get("index").and_then(Value::as_f64)
}

/// `projectNodeMove`: a Project among Projects (no parent), else a node under a Project or group.
pub(crate) async fn move_node(store: &ProjectStore, msg: &Value) -> Result<(), ProjectError> {
    let state = store.load().await?;
    let node_id = text(msg, "nodeId");
    let project = node_id.filter(|id| state.projects.iter().any(|p| p.id == *id));
    if let (None, Some(id)) = (msg.get("parentId"), project) {
        #[expect(clippy::cast_precision_loss, reason = "a handful of Projects")]
        let fallback = state.projects.len() as f64 - 1.0;
        return store.move_project(id, index(msg).unwrap_or(fallback)).await;
    }
    let target = target_for_parent(&state, msg.get("parentId"))?;
    // Node passes the id as it came: a node that is not a string is not found by the store.
    let node_id = node_id.unwrap_or_default();
    store
        .move_node(
            node_id,
            &target.project_id,
            target.group_id.as_deref(),
            index(msg),
        )
        .await
}
