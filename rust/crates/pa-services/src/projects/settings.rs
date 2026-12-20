//! Port of `settingsLayers.ts`: Project and folder settings layered over the scheduler's
//! defaults, kept in `~/.pixel-agents/project-settings.json` (written as `DurableJsonFile`
//! writes: a synced `.tmp` renamed over the file; an unusable file is moved aside first).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::ledger::text::{iso_time, now_ms};

use super::config::LAYOUT_FILE_DIR;
use super::error::ProjectError;
use super::paths;
use super::ports::{FolderSettings, NodePorts};
use super::squad::{
    SETTING_FIELDS, global_layer, is_squad_settings, same_value, squad_default, squad_fields,
    valid_setting,
};
use super::tree::TreeNode;

const FILE_NAME: &str = "project-settings.json";
const NOT_FOUND: &str = "Không tìm thấy Project hoặc thư mục.";
const NO_PROJECT: &str = "Không tìm thấy Project.";
const NOT_EDITABLE: &str = "Chỉ có thể sửa cài đặt cho Project hoặc thư mục.";
const BAD_VALUE: &str = "Giá trị cài đặt không hợp lệ.";

/// The two layers the file keeps, as stored (raw entries stay as read until changed).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Layers {
    pub(crate) projects: Map<String, Value>,
    pub(crate) folder_overrides: Map<String, Value>,
}

/// `project-settings.json`.
pub(crate) struct SettingsFile {
    directory: PathBuf,
    /// Held across each read-change-write: requests run in parallel tasks, and two writers would
    /// lose a change or share the temp file (one per host process, like the file).
    writes: tokio::sync::Mutex<()>,
}

impl SettingsFile {
    /// The file under `home`'s `.pixel-agents`.
    pub(crate) fn for_home(home: &Path) -> Self {
        Self {
            directory: home.join(LAYOUT_FILE_DIR),
            writes: tokio::sync::Mutex::new(()),
        }
    }

    fn path(&self) -> PathBuf {
        self.directory.join(FILE_NAME)
    }

    /// `parseSettingsFile` over the file; an unusable one is moved aside and reads as empty.
    pub(crate) async fn load(&self) -> Result<Layers, ProjectError> {
        let bytes = match tokio::fs::read(self.path()).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Layers::default());
            }
            Err(error) => return Err(error.into()),
        };
        let raw = serde_json::from_slice::<Value>(&bytes).ok();
        if raw == Some(Value::Null) {
            return Ok(Layers::default());
        }
        if let Some(layers) = raw.as_ref().and_then(parse_layers) {
            return Ok(layers);
        }
        let stamp = iso_time(now_ms()).replace([':', '.'], "-");
        let aside = self
            .directory
            .join(format!("project-settings.corrupt-{stamp}.json"));
        tokio::fs::rename(self.path(), aside).await?;
        Ok(Layers::default())
    }

    /// Replaces the file; resolves once the new content is on disk.
    pub(crate) async fn save(&self, layers: &Layers) -> Result<(), ProjectError> {
        use tokio::io::AsyncWriteExt;
        let value = json!({
            "version": 1,
            "projects": layers.projects,
            "folderOverrides": layers.folder_overrides,
        });
        let text = serde_json::to_string_pretty(&value)
            .map_err(|error| ProjectError::Plain(error.to_string()))?;
        tokio::fs::create_dir_all(&self.directory).await?;
        let tmp = self.directory.join(format!("{FILE_NAME}.tmp"));
        let mut handle = tokio::fs::File::create(&tmp).await?;
        handle.write_all(text.as_bytes()).await?;
        handle.sync_all().await?;
        drop(handle);
        tokio::fs::rename(&tmp, self.path()).await?;
        Ok(())
    }
}

fn parse_layers(raw: &Value) -> Option<Layers> {
    let file = raw.as_object()?;
    if file.get("version").and_then(Value::as_f64) != Some(1.0) {
        return None;
    }
    Some(Layers {
        projects: file.get("projects")?.as_object()?.clone(),
        folder_overrides: file.get("folderOverrides")?.as_object()?.clone(),
    })
}

/// `cleanOverrides`: the valid fields of an entry, in field order.
pub(crate) fn clean_overrides(value: Option<&Value>) -> Map<String, Value> {
    let mut clean = Map::new();
    let Some(entry) = value.and_then(Value::as_object) else {
        return clean;
    };
    for field in SETTING_FIELDS {
        if let Some(value) = entry.get(field).filter(|value| valid_setting(field, value)) {
            clean.insert(field.to_owned(), value.clone());
        }
    }
    clean
}

/// `new Map(tree.nodes.map((node) => [node.id, node]))`: a later node with the same id wins.
pub(crate) fn node_index(nodes: &[TreeNode]) -> HashMap<&str, &TreeNode> {
    nodes
        .iter()
        .filter_map(|node| Some((node.text("id")?, node)))
        .collect()
}

/// `projectIdFor`: the Project above a node. A parent chain that loops (a checkout and its repo
/// share an id) ends without one instead of spinning.
pub(crate) fn project_id_for(node_id: &str, nodes: &HashMap<&str, &TreeNode>) -> Option<String> {
    let mut node = nodes.get(node_id).copied();
    for _ in 0..=nodes.len() {
        let current = node?;
        if current.text("kind") == Some("project") {
            return current.text("id").map(str::to_owned);
        }
        node = current
            .text("parentId")
            .and_then(|parent| nodes.get(parent).copied());
    }
    None
}

/// `folderPathFor`: a folder node's resolved path, or the refusal for any other node.
fn folder_path_for(node: &TreeNode) -> Result<String, ProjectError> {
    match (node.text("kind"), node.text("path")) {
        (Some("folder"), Some(path)) => Ok(paths::resolve(path)),
        _ => Err(ProjectError::user(NOT_EDITABLE)),
    }
}

/// `legacyFolderOverrides`: what a folder's scheduler runs with that differs from the defaults.
fn legacy_overrides(current: &Value) -> Value {
    let mut overrides = Map::new();
    for field in squad_fields() {
        let Some(existing) = current.get(field) else {
            continue;
        };
        if !same_value(existing, &squad_default(field)) && valid_setting(field, existing) {
            overrides.insert(field.to_owned(), existing.clone());
        }
    }
    Value::Object(overrides)
}

/// `migrateLegacyFolders`: an open folder the file does not know yet keeps what its scheduler
/// runs with as its folder layer; the file is saved when one was added.
pub(crate) async fn migrate(
    file: &SettingsFile,
    targets: &[FolderSettings],
) -> Result<Layers, ProjectError> {
    let _held = file.writes.lock().await;
    migrate_held(file, targets).await
}

/// `migrate` with the file's write lock already held.
async fn migrate_held(
    file: &SettingsFile,
    targets: &[FolderSettings],
) -> Result<Layers, ProjectError> {
    let mut layers = file.load().await?;
    let mut changed = false;
    for target in targets {
        let folder = paths::resolve(&target.folder);
        if layers.folder_overrides.contains_key(&folder) {
            continue;
        }
        layers
            .folder_overrides
            .insert(folder, legacy_overrides(&target.settings));
        changed = true;
    }
    if changed {
        file.save(&layers).await?;
    }
    Ok(layers)
}

/// The values and the winning layer of every field (`getProjectSettings`).
pub(crate) struct Resolved {
    pub(crate) values: Map<String, Value>,
    pub(crate) sources: Map<String, Value>,
}

/// `getProjectSettings` without the reply: `node_id` `None` reads the global layer only.
pub(crate) async fn resolve(
    file: &SettingsFile,
    nodes: &[TreeNode],
    node_id: Option<&Value>,
    targets: &[FolderSettings],
) -> Result<Resolved, ProjectError> {
    let index = node_index(nodes);
    let node = match node_id {
        None => None,
        Some(id) => Some(
            id.as_str()
                .and_then(|id| index.get(id).copied())
                .ok_or_else(|| ProjectError::user(NOT_FOUND))?,
        ),
    };
    let project_id = node.and_then(|node| match node.text("kind") {
        Some("project") => node.text("id").map(str::to_owned),
        _ => project_id_for(node.text("id")?, &index),
    });
    let folder_path = match node {
        Some(node) if node.text("kind") == Some("folder") => Some(folder_path_for(node)?),
        _ => None,
    };
    let layers = migrate(file, targets).await?;
    let project = project_id.map_or_default(|id| clean_overrides(layers.projects.get(&id)));
    let folder =
        folder_path.map_or_default(|path| clean_overrides(layers.folder_overrides.get(&path)));
    Ok(pick_layers(&folder, &project))
}

fn pick_layers(folder: &Map<String, Value>, project: &Map<String, Value>) -> Resolved {
    let global: Map<String, Value> = global_layer()
        .into_iter()
        .map(|(field, value)| (field.to_owned(), value))
        .collect();
    let mut values = Map::new();
    let mut sources = Map::new();
    for field in SETTING_FIELDS {
        let layer = [
            (folder, "folder"),
            (project, "project"),
            (&global, "global"),
        ]
        .into_iter()
        .find_map(|(layer, name)| Some((layer.get(field)?, name)));
        if let Some((value, name)) = layer {
            values.insert(field.to_owned(), value.clone());
            sources.insert(field.to_owned(), Value::from(name));
        }
    }
    Resolved { values, sources }
}

/// Which layer a change writes, and what it does to the field.
pub(crate) enum Change<'a> {
    Set(&'a Value),
    Clear,
}

/// `setProjectSettings` / `clearProjectSettings` up to the save; the caller then reapplies.
pub(crate) async fn change(
    file: &SettingsFile,
    nodes: &[TreeNode],
    msg: &Value,
    targets: &[FolderSettings],
    change: Change<'_>,
) -> Result<(), ProjectError> {
    let field = msg.get("field").and_then(Value::as_str).unwrap_or_default();
    if let Change::Set(value) = change
        && !valid_setting(field, value)
    {
        return Err(ProjectError::user(BAD_VALUE));
    }
    let index = node_index(nodes);
    let node = msg
        .get("nodeId")
        .and_then(Value::as_str)
        .and_then(|id| index.get(id).copied())
        .ok_or_else(|| ProjectError::user(NOT_FOUND))?;
    let _held = file.writes.lock().await;
    let mut layers = migrate_held(file, targets).await?;
    let (layer, key) = if msg.get("scope").and_then(Value::as_str) == Some("project") {
        let project_id = match node.text("kind") {
            Some("project") => node.text("id").map(str::to_owned),
            _ => node.text("id").and_then(|id| project_id_for(id, &index)),
        };
        let key = project_id.ok_or_else(|| ProjectError::user(NO_PROJECT))?;
        (&mut layers.projects, key)
    } else {
        (&mut layers.folder_overrides, folder_path_for(node)?)
    };
    let mut entry = clean_overrides(layer.get(&key));
    match change {
        Change::Set(value) => {
            entry.insert(field.to_owned(), value.clone());
        }
        Change::Clear => {
            entry.remove(field);
        }
    }
    layer.insert(key, Value::Object(entry));
    file.save(&layers).await
}

/// `applyEffectiveFolderSettings`: every open folder's scheduler gets its inherited values.
pub(crate) async fn apply_effective(
    file: &SettingsFile,
    nodes: &[TreeNode],
    ports: &dyn NodePorts,
) -> Result<(), ProjectError> {
    let targets = ports.folder_settings().await?;
    let layers = migrate(file, &targets).await?;
    let index = node_index(nodes);
    let folder_ids: HashMap<String, &str> = nodes
        .iter()
        .filter(|node| node.text("kind") == Some("folder"))
        .filter_map(|node| Some((paths::resolve(node.text("path")?), node.text("id")?)))
        .collect();
    for target in &targets {
        let folder = paths::resolve(&target.folder);
        let project_id = folder_ids
            .get(&folder)
            .and_then(|id| project_id_for(id, &index));
        let next = effective_settings(&layers, project_id.as_deref(), &folder, &target.settings);
        if is_squad_settings(&next) {
            ports.apply_settings(&target.folder, &next).await?;
        }
    }
    Ok(())
}

/// The scheduler settings a folder runs with: its current ones under the resolved layers.
fn effective_settings(
    layers: &Layers,
    project_id: Option<&str>,
    folder: &str,
    current: &Value,
) -> Value {
    let mut resolved: Map<String, Value> = global_layer()
        .into_iter()
        .map(|(field, value)| (field.to_owned(), value))
        .collect();
    if let Some(project_id) = project_id {
        resolved.extend(clean_overrides(layers.projects.get(project_id)));
    }
    resolved.extend(clean_overrides(layers.folder_overrides.get(folder)));
    let mut next = current.as_object().cloned().unwrap_or_default();
    for field in squad_fields() {
        if let Some(value) = resolved.get(field) {
            next.insert(field.to_owned(), value.clone());
        }
    }
    Value::Object(next)
}
