//! The names of the user's tool servers. Only names are kept: what a server is started with is
//! skipped while the file is read, and never leaves this module.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;
use serde::de::IgnoredAny;

#[derive(Deserialize, Default)]
#[expect(clippy::zero_sized_map_values, reason = "only the names are kept")]
struct Config {
    #[serde(default, rename = "mcpServers")]
    servers: BTreeMap<String, IgnoredAny>,
    #[serde(default)]
    projects: BTreeMap<String, Project>,
}

#[derive(Deserialize, Default)]
#[expect(clippy::zero_sized_map_values, reason = "only the names are kept")]
struct Project {
    #[serde(default, rename = "mcpServers")]
    servers: BTreeMap<String, IgnoredAny>,
}

fn read(file: &Path) -> Config {
    let text = std::fs::read(file).ok();
    text.and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

/// What `claude` would start in `folder`: the user's servers (`user` is its `.claude.json`), the
/// ones it keeps for that folder, and the folder's own `.mcp.json`. A file that cannot be read
/// adds nothing.
#[must_use]
pub fn server_names(user: &Path, folder: &str) -> Vec<String> {
    let mut all = read(user);
    let mut names: BTreeSet<String> = std::mem::take(&mut all.servers).into_keys().collect();
    let slashed = folder.replace('\\', "/");
    let theirs = all
        .projects
        .remove(folder)
        .or_else(|| all.projects.remove(&slashed));
    names.extend(theirs.unwrap_or_default().servers.into_keys());
    names.extend(
        read(&Path::new(folder).join(".mcp.json"))
            .servers
            .into_keys(),
    );
    names.into_iter().collect()
}
