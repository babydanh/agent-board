//! Workspace file access for the company file browser
//! (`server/src/company/workspaceFiles.ts`): every path is workspace-relative,
//! checked lexically and again after resolving links, and read in pages.
//!
//! Scope: stateless functions over one folder root per call.

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use base64::Engine as _;
use serde_json::{Map, Value, json};

use crate::company::error::Failure;

const DEFAULT_PAGE_BYTES: f64 = 64.0 * 1024.0;
const MAX_PAGE_BYTES: f64 = 256.0 * 1024.0;
const BINARY_SNIFF_BYTES: usize = 8000;
const IGNORED_NAMES: [&str; 14] = [
    ".git",
    ".hg",
    ".svn",
    ".idea",
    ".vscode-test",
    ".next",
    ".nuxt",
    ".turbo",
    ".venv",
    "__pycache__",
    "node_modules",
    "dist",
    "build",
    "coverage",
];
const TEXT_MEDIA_TYPES: [(&str, &str); 19] = [
    (".css", "text/css"),
    (".html", "text/html"),
    (".json", "application/json"),
    (".js", "text/javascript"),
    (".jsx", "text/javascript"),
    (".log", "text/plain"),
    (".md", "text/markdown"),
    (".mjs", "text/javascript"),
    (".cjs", "text/javascript"),
    (".py", "text/x-python"),
    (".rb", "text/x-ruby"),
    (".sh", "text/x-shellscript"),
    (".sql", "application/sql"),
    (".toml", "application/toml"),
    (".ts", "text/typescript"),
    (".tsx", "text/typescript"),
    (".txt", "text/plain"),
    (".yaml", "application/yaml"),
    (".yml", "application/yaml"),
];

/// `path.resolve(root, relative)`: lexical, `..` never climbs above the root of the drive.
fn lexical(root: &Path, relative: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for part in root.join(relative).components() {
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

fn key(path: &Path) -> Vec<String> {
    path.components()
        .map(|c| {
            let text = c.as_os_str().to_string_lossy().into_owned();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text
            }
        })
        .collect()
}

/// `isInside`: the root itself or a path under it.
fn is_inside(root: &Path, candidate: &Path) -> bool {
    let (root, candidate) = (key(root), key(candidate));
    candidate.len() >= root.len() && candidate[..root.len()] == root[..]
}

fn realpath(path: &Path) -> std::io::Result<PathBuf> {
    use pa_domain::company::store::FileStore as _;
    crate::company::os_fs::OsFs.canonicalize(path)
}

fn io_failure(error: &std::io::Error) -> Failure {
    Failure::new("company_command_failed", error.to_string())
}

/// `resolveInsideWorkspace`.
fn resolve_inside(root: &str, relative: &str) -> Result<PathBuf, Failure> {
    let real_root = realpath(Path::new(root)).map_err(|_| {
        Failure::new(
            "invalid_workspace",
            format!("Workspace unavailable: {root}"),
        )
    })?;
    let target = lexical(&real_root, relative);
    if !is_inside(&real_root, &target) {
        return Err(Failure::new(
            "path_outside_workspace",
            format!("Path escapes the workspace: {relative}"),
        ));
    }
    let real = realpath(&target).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => {
            Failure::new("file_not_found", format!("No such path: {relative}"))
        }
        _ => io_failure(&error),
    })?;
    if !is_inside(&real_root, &real) {
        return Err(Failure::new(
            "path_outside_workspace",
            format!("Path resolves outside the workspace: {relative}"),
        ));
    }
    Ok(real)
}

/// `toRelative`: workspace-relative with `/` separators.
fn to_relative(root: &str, absolute: &Path) -> String {
    let real_root = realpath(Path::new(root)).unwrap_or_else(|_| PathBuf::from(root));
    let skip = key(&real_root).len();
    let parts: Vec<String> = absolute
        .components()
        .skip(skip)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

/// `Date.toISOString()` of a file time.
#[must_use]
pub fn iso(time: SystemTime) -> String {
    let millis = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    let (days, ms) = (millis.div_euclid(86_400_000), millis.rem_euclid(86_400_000));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn entry_of(root: &str, entry: &std::fs::DirEntry) -> Option<Value> {
    let name = entry.file_name().to_string_lossy().into_owned();
    if IGNORED_NAMES.contains(&name.as_str()) {
        return None;
    }
    let is_directory = entry.file_type().ok()?.is_dir();
    // Follows links for size and time, never for listing.
    let meta = std::fs::metadata(entry.path()).ok()?;
    let mut out = json!({ "name": name, "path": to_relative(root, &entry.path()), "kind": if is_directory { "directory" } else { "file" } });
    if !is_directory {
        out["sizeBytes"] = json!(meta.len());
    }
    if let Ok(modified) = meta.modified() {
        out["modifiedAt"] = json!(iso(modified));
    }
    Some(out)
}

/// `listWorkspaceFiles`.
///
/// # Errors
/// Node's refusals for an escaping, missing or non-directory path.
pub fn list(root: &str, relative: &str) -> Result<Vec<Value>, Failure> {
    let directory = resolve_inside(root, relative)?;
    if !directory.is_dir() {
        return Err(Failure::new(
            "not_a_directory",
            format!("Not a directory: {relative}"),
        ));
    }
    let read = std::fs::read_dir(&directory).map_err(|e| io_failure(&e))?;
    let mut entries: Vec<Value> = read.flatten().filter_map(|e| entry_of(root, &e)).collect();
    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(entries)
}

fn media_type(path: &Path) -> &'static str {
    let extension = path.extension().map_or_else(String::new, |e| {
        format!(".{}", e.to_string_lossy().to_lowercase())
    });
    TEXT_MEDIA_TYPES
        .iter()
        .find(|(ext, _)| *ext == extension)
        .map_or("application/octet-stream", |(_, media)| media)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 1..=MAX_PAGE_BYTES first"
)]
fn page_size(limit: f64) -> usize {
    let floored = limit.floor();
    let chosen = if floored == 0.0 || floored.is_nan() {
        DEFAULT_PAGE_BYTES
    } else {
        floored
    };
    chosen.clamp(1.0, MAX_PAGE_BYTES) as usize
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a positive finite offset"
)]
fn safe_offset(offset: f64) -> u64 {
    if offset.is_finite() && offset > 0.0 {
        offset.floor() as u64
    } else {
        0
    }
}

/// `readWorkspaceFile`.
///
/// # Errors
/// Node's refusals for an escaping, missing or non-file path.
pub fn read(root: &str, relative: &str, offset: f64, limit: f64) -> Result<Value, Failure> {
    let file = resolve_inside(root, relative)?;
    let meta = std::fs::metadata(&file).map_err(|e| io_failure(&e))?;
    if !meta.is_file() {
        return Err(Failure::new(
            "not_a_file",
            format!("Not a file: {relative}"),
        ));
    }
    let (size, start) = (page_size(limit), safe_offset(offset));
    let mut bytes = Vec::with_capacity(size);
    let mut handle = std::fs::File::open(&file).map_err(|e| io_failure(&e))?;
    handle
        .seek(SeekFrom::Start(start))
        .map_err(|e| io_failure(&e))?;
    handle
        .take(size as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| io_failure(&e))?;
    let media = media_type(&file);
    let binary = bytes[..bytes.len().min(BINARY_SNIFF_BYTES)].contains(&0)
        || media == "application/octet-stream";
    let mut content = Map::new();
    content.insert("path".into(), json!(to_relative(root, &file)));
    content.insert("totalBytes".into(), json!(meta.len()));
    content.insert("offset".into(), json!(start));
    content.insert(
        "encoding".into(),
        json!(if binary { "base64" } else { "utf8" }),
    );
    if binary {
        content.insert(
            "dataBase64".into(),
            json!(base64::engine::general_purpose::STANDARD.encode(&bytes)),
        );
    } else {
        content.insert("text".into(), json!(String::from_utf8_lossy(&bytes)));
    }
    content.insert("mediaType".into(), json!(media));
    content.insert(
        "truncated".into(),
        json!(start + (bytes.len() as u64) < meta.len()),
    );
    Ok(Value::Object(content))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pa-files-{}",
            crate::discovery::random_uuid().unwrap_or_default()
        ));
        std::fs::create_dir_all(dir.join("src")).expect("dir");
        std::fs::write(dir.join("README.md"), "# Fixture\nhello\n").expect("write");
        std::fs::write(
            dir.join("src").join("main.ts"),
            "export const answer = 42;\n",
        )
        .expect("write");
        std::fs::write(dir.join("blob.bin"), [0_u8, 1, 2, 0, 255]).expect("write");
        std::fs::create_dir_all(dir.join("node_modules")).expect("dir");
        dir
    }

    #[test]
    fn lists_like_node_and_refuses_an_escape() {
        let dir = fixture();
        let root = dir.to_string_lossy().into_owned();
        let names: Vec<_> = list(&root, "")
            .expect("list")
            .iter()
            .map(|e| e["name"].clone())
            .collect();
        assert_eq!(
            names,
            vec![json!("README.md"), json!("blob.bin"), json!("src")]
        );
        assert_eq!(list(&root, "src").expect("src")[0]["path"], "src/main.ts");
        let escape = list(&root, "../outside").expect_err("escape");
        assert_eq!(
            (escape.code.as_str(), escape.message.as_deref()),
            (
                "path_outside_workspace",
                Some("Path escapes the workspace: ../outside")
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_pages_text_and_binary() {
        let dir = fixture();
        let root = dir.to_string_lossy().into_owned();
        let page = read(&root, "src/main.ts", 7.0, 5.0).expect("page");
        assert_eq!(
            (
                page["text"].clone(),
                page["truncated"].clone(),
                page["mediaType"].clone()
            ),
            (json!("const"), json!(true), json!("text/typescript"))
        );
        let blob = read(&root, "blob.bin", 0.0, DEFAULT_PAGE_BYTES).expect("blob");
        assert_eq!(
            (blob["encoding"].clone(), blob["dataBase64"].clone()),
            (json!("base64"), json!("AAECAP8="))
        );
        assert_eq!(
            read(&root, "missing.txt", 0.0, 0.0)
                .expect_err("missing")
                .code,
            "file_not_found"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn iso_matches_to_iso_string() {
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_123);
        assert_eq!(iso(t), "2023-11-14T22:13:20.123Z");
    }
}
