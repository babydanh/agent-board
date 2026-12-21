//! `checkDeclaredPrerequisite` + `checkManifestName` (`companyRuntime.ts` 327-410): one
//! Contract-declared environment prerequisite decided from facts on this machine. Only a path
//! that exists (`file:`, `dir:` or a bare workspace path) and a manifest whose declared name
//! matches (`package.json:`) count; anything else is unsupported, and unsupported is not met, so
//! verification blocks before any command starts.
//!
//! Scope: per call; nothing is kept.

use std::path::{Component, Path, PathBuf};

use pa_domain::company::work_items::js::js_trim;

/// `WORKSPACE_ONLY_PREREQUISITES`, in Node's key order (`''` is the bare workspace path).
const KINDS: [&str; 4] = ["file:", "dir:", "package.json:", ""];

/// `path.resolve(root, value)` without touching the disk.
fn resolve(root: &Path, value: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for part in root.join(value).components() {
        match part {
            Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `None` when the prerequisite holds, else why not (Node's reason text).
#[must_use]
pub fn check_declared_prerequisite(requirement: &str, root: &Path) -> Option<String> {
    // `indexOf(':')` below 1 (none, or a leading colon) is the bare-path kind.
    let colon = requirement.find(':').filter(|&at| at >= 1);
    let (kind_key, value) = match colon {
        Some(at) => (
            format!("{}:", &requirement[..at]),
            js_trim(&requirement[at + 1..]),
        ),
        None => (String::new(), js_trim(requirement)),
    };
    if !KINDS.contains(&kind_key.as_str()) {
        let named: Vec<&str> = KINDS.iter().copied().filter(|k| !k.is_empty()).collect();
        return Some(format!(
            "{requirement} declares no checkable prerequisite kind; only {} and a bare workspace path can be verified.",
            named.join(", ")
        ));
    }
    if value.is_empty() {
        return Some(format!("{requirement} names nothing to check."));
    }
    if kind_key == "package.json:" {
        return check_manifest_name(root, value);
    }
    let target = resolve(root, value);
    let Ok(stats) = std::fs::metadata(&target) else {
        return Some(format!("{} does not exist.", target.display()));
    };
    let want_directory = kind_key == "dir:";
    if want_directory == stats.is_dir() {
        return None;
    }
    let what = if want_directory {
        "a directory"
    } else {
        "a file"
    };
    Some(format!("{} is not {what}.", target.display()))
}

/// The manifest's own declared name compared with the one the prerequisite claims; reading the
/// file is the whole check.
fn check_manifest_name(root: &Path, expected: &str) -> Option<String> {
    let manifest = root.join("package.json");
    let parsed = std::fs::read_to_string(&manifest)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let Some(parsed) = parsed else {
        return Some(format!("{} could not be read.", manifest.display()));
    };
    let Some(declared) = parsed.get("name").and_then(serde_json::Value::as_str) else {
        return Some(format!("{} declares no name.", manifest.display()));
    };
    if declared == expected {
        None
    } else {
        Some(format!(
            "{} declares {declared}, not {expected}.",
            manifest.display()
        ))
    }
}
