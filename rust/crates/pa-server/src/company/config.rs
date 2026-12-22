//! The two company lists kept in `~/.pixel-agents/config.json`
//! (`configPersistence.ts`): recent folders and folder display names. The
//! file is shared with the other board settings, so every write reads the
//! whole object, changes only its own key and writes it back through a temp
//! file and a rename, as Node's `writeConfig` does.
//!
//! Scope: one file per home; no cache (Node re-reads it on every call).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value};

use crate::egress::path_key;

/// `RECENT_COMPANY_WORKSPACES_LIMIT`.
const RECENT_LIMIT: usize = 10;
/// `COMPANY_FOLDER_NAMES_LIMIT`.
const NAMES_LIMIT: usize = 500;
/// `COMPANY_FOLDER_NAME_MAX_LENGTH`, in characters.
const NAME_MAX_CHARS: usize = 80;

/// One read-modify-write of config.json at a time: commands run on several
/// threads, and two writers would lose one change (Node's writes are synchronous).
static CONFIG_LOCK: Mutex<()> = Mutex::new(());

fn locked() -> MutexGuard<'static, ()> {
    CONFIG_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `config.json` under `<home>/.pixel-agents`.
#[must_use]
pub fn config_path(home: &Path) -> PathBuf {
    home.join(".pixel-agents").join("config.json")
}

fn read(home: &Path) -> Map<String, Value> {
    std::fs::read(config_path(home))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| match value {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
}

fn write(home: &Path, config: &Map<String, Value>) -> bool {
    let file = config_path(home);
    let Some(dir) = file.parent() else {
        return false;
    };
    let Ok(text) = serde_json::to_string_pretty(config) else {
        return false;
    };
    let unique = crate::discovery::random_uuid().unwrap_or_default();
    let tmp = file.with_extension(format!("json.{}-{unique}.tmp", std::process::id()));
    let landed = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&tmp, text))
        .and_then(|()| std::fs::rename(&tmp, &file));
    if let Err(error) = &landed {
        eprintln!("[Pixel Agents] Failed to write config file: {error}");
    }
    landed.is_ok()
}

/// `readRecentCompanyWorkspaces`: absolute strings only, newest first.
#[must_use]
pub fn recents(home: &Path) -> Vec<String> {
    let config = read(home);
    let list = config
        .get("recentCompanyWorkspaces")
        .and_then(Value::as_array);
    list.map_or_else(Vec::new, |items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .filter(|p| Path::new(p).is_absolute())
            .map(str::to_owned)
            .take(RECENT_LIMIT)
            .collect()
    })
}

fn same(a: &str, b: &str) -> bool {
    path_key(a) == path_key(b)
}

/// `rememberRecentCompanyWorkspace`: to the front, writing only on a change.
pub fn remember(home: &Path, workspace: &str) {
    let _turn = locked();
    let current = recents(home);
    let mut next = vec![workspace.to_owned()];
    next.extend(current.iter().filter(|e| !same(e, workspace)).cloned());
    next.truncate(RECENT_LIMIT);
    if next == current {
        return;
    }
    let mut config = read(home);
    config.insert("recentCompanyWorkspaces".to_owned(), Value::from(next));
    write(home, &config);
}

/// `forgetRecentCompanyWorkspace`: true when the list no longer holds it.
#[must_use]
pub fn forget(home: &Path, workspace: &str) -> bool {
    let _turn = locked();
    let current = recents(home);
    let next: Vec<String> = current
        .iter()
        .filter(|e| !same(e, workspace))
        .cloned()
        .collect();
    if next.len() == current.len() {
        return true;
    }
    let mut config = read(home);
    config.insert("recentCompanyWorkspaces".to_owned(), Value::from(next));
    write(home, &config)
}

/// `normaliseCompanyFolderName`.
fn normalise(raw: &str) -> Option<String> {
    let capped: String = raw.trim().chars().take(NAME_MAX_CHARS).collect();
    let capped = capped.trim();
    (!capped.is_empty()).then(|| capped.to_owned())
}

/// `readCompanyFolderNames`: path key to name, in file order.
#[must_use]
pub fn names(home: &Path) -> Vec<(String, String)> {
    let config = read(home);
    let Some(Value::Object(raw)) = config.get("companyFolderNames") else {
        return Vec::new();
    };
    raw.iter()
        .filter(|(key, _)| Path::new(key).is_absolute())
        .filter_map(|(key, value)| Some((path_key(key), normalise(value.as_str()?)?)))
        .collect()
}

/// `companyFolderNameFor`.
#[must_use]
pub fn name_for(names: &[(String, String)], workspace: &str) -> Option<String> {
    let key = path_key(workspace);
    names
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, n)| n.clone())
}

/// `setCompanyFolderName`: true when the write landed.
#[must_use]
pub fn set_name(home: &Path, canonical: &str, name: Option<&str>) -> bool {
    let _turn = locked();
    let key = path_key(canonical);
    let mut next: Vec<(String, String)> =
        names(home).into_iter().filter(|(k, _)| *k != key).collect();
    if let Some(name) = name.and_then(normalise) {
        next.push((key, name));
    }
    let skip = next.len().saturating_sub(NAMES_LIMIT);
    let map: Map<String, Value> = next
        .into_iter()
        .skip(skip)
        .map(|(k, n)| (k, Value::from(n)))
        .collect();
    let mut config = read(home);
    config.insert("companyFolderNames".to_owned(), Value::Object(map));
    write(home, &config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pa-config-{}",
            crate::discovery::random_uuid().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap_or(());
        dir
    }

    #[test]
    fn remember_keeps_other_settings_and_puts_the_folder_first() {
        let home = home();
        std::fs::create_dir_all(home.join(".pixel-agents")).unwrap_or(());
        std::fs::write(
            config_path(&home),
            r#"{"soundEnabled":false,"recentCompanyWorkspaces":["C:/a"]}"#,
        )
        .unwrap_or(());
        let b = home.join("b").to_string_lossy().into_owned();
        remember(&home, &b);
        let config = read(&home);
        assert_eq!(config.get("soundEnabled"), Some(&Value::Bool(false)));
        assert_eq!(recents(&home).first(), Some(&b));
        assert!(forget(&home, &b));
        assert!(!recents(&home).contains(&b));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_blank_name_clears_and_a_long_one_is_capped() {
        let home = home();
        let folder = home.join("f").to_string_lossy().into_owned();
        assert!(set_name(&home, &folder, Some(&"x".repeat(200))));
        assert_eq!(
            name_for(&names(&home), &folder).map(|n| n.chars().count()),
            Some(80)
        );
        assert!(set_name(&home, &folder, Some("   ")));
        assert_eq!(name_for(&names(&home), &folder), None);
        let _ = std::fs::remove_dir_all(&home);
    }
}
