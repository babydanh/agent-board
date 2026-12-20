//! The two `config.json` reads the project store needs, as `configPersistence.ts`
//! does them: `readRecentCompanyWorkspaces`, `readCompanyFolderNames` and
//! `companyFolderNameFor`. The home folder is given (Node's `os.homedir()`).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use super::paths;
use super::text::js_trim;

/// `LAYOUT_FILE_DIR`: the board's folder under the home folder.
pub(crate) const LAYOUT_FILE_DIR: &str = ".pixel-agents";
const CONFIG_FILE_NAME: &str = "config.json";
const RECENT_COMPANY_WORKSPACES_LIMIT: usize = 10;
const COMPANY_FOLDER_NAMES_LIMIT: usize = 500;
const COMPANY_FOLDER_NAME_MAX_LENGTH: usize = 80;

/// Display names keyed by `toPathKey` of the folder.
pub(crate) type FolderNames = HashMap<String, String>;

fn config_path(home: &Path) -> PathBuf {
    home.join(LAYOUT_FILE_DIR).join(CONFIG_FILE_NAME)
}

/// The config file as JSON; anything but an object reads as an empty config.
fn read_text(home: &Path) -> Option<String> {
    let text = std::fs::read(config_path(home)).ok()?;
    let text = String::from_utf8_lossy(&text).into_owned();
    serde_json::from_str::<Value>(&text)
        .ok()?
        .is_object()
        .then_some(text)
}

/// Company workspace folders most recently opened, newest first.
pub(crate) fn read_recent_company_workspaces(home: &Path) -> Vec<String> {
    let Some(text) = read_text(home) else {
        return Vec::new();
    };
    let config: Value = serde_json::from_str(&text).unwrap_or_default();
    parse_recent(config.get("recentCompanyWorkspaces"))
}

/// Display names for Company folders, keyed by path key.
pub(crate) fn read_company_folder_names(home: &Path) -> FolderNames {
    let Some(text) = read_text(home) else {
        return FolderNames::new();
    };
    let names = serde_json::from_str::<NamesOnly>(&text).map_or_default(|config| config.names.0);
    parse_names(names)
}

/// The display name of the folder at this path; any spelling of it finds the same name.
pub(crate) fn company_folder_name_for(names: &FolderNames, workspace_path: &str) -> Option<String> {
    names.get(&paths::to_path_key(workspace_path)).cloned()
}

/// `parseRecentCompanyWorkspaces`: strings only, blanks and spelling duplicates dropped, capped.
fn parse_recent(raw: Option<&Value>) -> Vec<String> {
    let Some(entries) = raw.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for entry in entries.iter().filter_map(Value::as_str) {
        if js_trim(entry).is_empty() {
            continue;
        }
        let key = paths::to_path_key(entry);
        if out.iter().any(|kept| paths::to_path_key(kept) == key) {
            continue;
        }
        out.push(entry.to_owned());
        if out.len() == RECENT_COMPANY_WORKSPACES_LIMIT {
            break;
        }
    }
    out
}

/// `normaliseCompanyFolderName`: trimmed, at most 80 code points, never blank.
fn normalise_name(raw: &str) -> Option<String> {
    let trimmed = js_trim(raw);
    if trimmed.is_empty() {
        return None;
    }
    let capped: String = trimmed
        .chars()
        .take(COMPANY_FOLDER_NAME_MAX_LENGTH)
        .collect();
    let capped = js_trim(&capped);
    (!capped.is_empty()).then(|| capped.to_owned())
}

/// `parseCompanyFolderNames`: absolute keys folded with `toPathKey`; the newest 500 survive.
fn parse_names(entries: Vec<(String, Value)>) -> FolderNames {
    let mut by_key: Vec<(String, String)> = Vec::new();
    for (workspace_path, value) in entries {
        let Some(value) = value.as_str() else {
            continue;
        };
        if !paths::is_absolute(&workspace_path) {
            continue;
        }
        let Some(name) = normalise_name(value) else {
            continue;
        };
        let key = paths::to_path_key(&workspace_path);
        by_key.retain(|(kept, _)| *kept != key);
        by_key.push((key, name));
    }
    let skip = by_key.len().saturating_sub(COMPANY_FOLDER_NAMES_LIMIT);
    by_key.into_iter().skip(skip).collect()
}

/// The `companyFolderNames` field alone, with its entries in file order.
#[derive(Deserialize)]
struct NamesOnly {
    #[serde(rename = "companyFolderNames", default)]
    names: OrderedEntries,
}

/// A JSON object's entries in file order; any other value reads as none.
#[derive(Default)]
struct OrderedEntries(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for OrderedEntries {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(EntriesVisitor)
    }
}

struct EntriesVisitor;

impl<'de> Visitor<'de> for EntriesVisitor {
    type Value = OrderedEntries;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut entries = Vec::new();
        while let Some(entry) = map.next_entry::<String, Value>()? {
            entries.push(entry);
        }
        Ok(OrderedEntries(entries))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(OrderedEntries::default())
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
        Ok(OrderedEntries::default())
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
        Ok(OrderedEntries::default())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
        Ok(OrderedEntries::default())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
        Ok(OrderedEntries::default())
    }

    fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
        Ok(OrderedEntries::default())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(OrderedEntries::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::test_support::TempDir;

    fn home_with(config: &str) -> TempDir {
        let home = TempDir::new("config");
        std::fs::create_dir_all(home.path().join(LAYOUT_FILE_DIR)).unwrap();
        std::fs::write(config_path(home.path()), config).unwrap();
        home
    }

    #[test]
    fn recent_folders_should_drop_blanks_and_spelling_duplicates() {
        let folder = std::env::temp_dir()
            .join("pa-recent")
            .to_string_lossy()
            .into_owned();
        let config =
            serde_json::json!({"recentCompanyWorkspaces": [folder, " ", 3, format!("{folder}/")]});
        let home = home_with(&config.to_string());
        assert_eq!(read_recent_company_workspaces(home.path()), vec![folder]);
    }

    #[test]
    fn folder_names_should_keep_the_later_spelling_of_one_folder_and_trim_the_name() {
        let folder = std::env::temp_dir()
            .join("pa-names")
            .to_string_lossy()
            .into_owned();
        let config = format!(
            "{{\"companyFolderNames\": {{{a}: \"Cũ\", \"relative\": \"x\", {b}: \"  Mới  \"}}}}",
            a = serde_json::to_string(&folder).unwrap(),
            b = serde_json::to_string(&format!("{folder}/")).unwrap(),
        );
        let home = home_with(&config);
        let names = read_company_folder_names(home.path());
        assert_eq!(names.len(), 1);
        assert_eq!(
            company_folder_name_for(&names, &folder).as_deref(),
            Some("Mới")
        );
    }

    #[test]
    fn a_config_that_is_not_an_object_should_read_as_empty() {
        let home = home_with("[1]");
        assert_eq!(
            read_recent_company_workspaces(home.path()),
            Vec::<String>::new()
        );
        assert_eq!(read_company_folder_names(home.path()), FolderNames::new());
    }
}
