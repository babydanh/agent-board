//! The omp session files one working folder owns, ported from
//! `server/src/company/ompSessionFiles.ts` (task 3.9, port-only, design §12b.2 P): the directory
//! omp derives from a folder, the head reads (title, cwd), the listing and the two guarded
//! operations (prove a client path is a session file of the folder, delete a recorded one).
//!
//! Scope: per folder. Every function takes the directories it works in (the omp sessions root,
//! the home and temp directories, the folder directories) as arguments; nothing reads the
//! environment, keeps state, or belongs to a Node generation or a socket.
//!
//! Decisions (differences from Node):
//! - `PI_CODING_AGENT_DIR` / `PI_CONFIG_DIR` come in as [`OmpEnv`], and `os.homedir()` / `os.tmpdir()` as
//!   arguments, so the host reads the process environment once.
//! - An absolute `PI_CONFIG_DIR` is joined under the home as `path.join` does; a Windows drive
//!   prefix is dropped (`D:\cfg` gives `<home>\cfg`), where Node keeps `D:` as a segment
//!   (`<home>\D:\cfg`), a name Windows cannot open.
//! - Paths are resolved lexically ([`lexical_resolve`](crate::company::policy::paths::lexical_resolve)):
//!   a relative path is kept relative, never joined to a process cwd. Callers pass absolute paths.
//! - On Windows the path containment test compares components case-insensitively (as Node's
//!   `path.relative` does there); elsewhere it is case-sensitive.
//! - A title is cut to 200 UTF-16 units like `String.slice`, except that a surrogate pair at the cut
//!   is dropped whole instead of leaving half of it.
//! - The listing reads titles one after the other (Node reads them concurrently) and returns an
//!   `io::Error` for a directory that cannot be listed for a reason other than "not found", as Node
//!   rethrows it.
//! - Modification times are clamped at the epoch and printed with millisecond precision, like
//!   `Date.toISOString`.
//!
//! Node cases ported (`ompSessionFiles.test.ts`):
//! - "encodes a drive root the way omp does" (Windows) / "encodes an absolute folder with dashes"
//! - "uses the temp and home scopes for folders inside them"
//! - "honours `PI_CODING_AGENT_DIR`, then `PI_CONFIG_DIR`, then the default folder"
//! - "reads a title line from the head of the file, trimmed"
//! - "reads a title carried by the session header on the second line"
//! - "returns nothing for a file without a title or one that cannot be read"
//! - "reads the cwd the session header names"
//! - "answers nothing for a header without a cwd, a cwd off the first line, or an unreadable file"
//! - "lists nothing for a folder that has no session directory yet"
//! - "lists only .jsonl files, newest first, with titles and board session links"
//! - "merges several directories newest first, and lists a directory named twice once"
//! - "caps the listing at the newest entries"
//! - "accepts a .jsonl file inside the folder and returns its resolved path"
//! - "refuses a relative path, a non-.jsonl file, and a file that does not exist"
//! - "refuses a file outside the folder, including one reached through .."
//! - "accepts a file in any listed directory and refuses one in none of them"
//! - "deletes a .jsonl file that resolves inside one of the roots"
//! - "leaves a file outside every root, a non-.jsonl file, and a missing file alone"

mod files;
mod head;
#[cfg(test)]
mod tests;

use std::path::{Component, Path, PathBuf};

use crate::company::policy::paths::lexical_resolve;
use crate::company::store::FileStore;

pub use files::{
    OMP_SESSION_LIST_LIMIT, assert_omp_session_file_in, list_omp_session_files,
    remove_session_file_within,
};
pub(crate) use head::js_trim;
pub use head::{read_omp_session_cwd, read_omp_session_title};

/// The two environment values omp's agent directory depends on (Node's `Environment`).
#[derive(Debug, Clone, Copy, Default)]
pub struct OmpEnv<'a> {
    /// `PI_CODING_AGENT_DIR`; an empty value counts as unset.
    pub coding_agent_dir: Option<&'a str>,
    /// `PI_CONFIG_DIR`; unset means `.omp`.
    pub config_dir: Option<&'a str>,
}

/// Root of omp's session tree: `PI_CODING_AGENT_DIR` when set, else
/// `<home>/<PI_CONFIG_DIR or .omp>/agent`, then `sessions`. Profile overrides (`PI_PROFILE`) are not
/// mirrored.
#[must_use]
pub fn omp_sessions_root(env: &OmpEnv<'_>, home: &Path) -> PathBuf {
    let agent_dir = match env.coding_agent_dir {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => {
            // `path.join` concatenates: an absolute PI_CONFIG_DIR still lands under the home,
            // so its root and drive prefix are dropped before joining.
            let config = Path::new(env.config_dir.unwrap_or(".omp"));
            let relative = config
                .components()
                .filter(|part| !matches!(part, Component::Prefix(_) | Component::RootDir));
            home.join(relative.collect::<PathBuf>()).join("agent")
        }
    };
    lexical_resolve(None, &agent_dir.join("sessions"))
}

/// Canonical path omp compares folders by: resolved, then realpath when the folder exists.
fn canonical_path(fs: &impl FileStore, input: &Path) -> PathBuf {
    let resolved = lexical_resolve(None, input);
    fs.canonicalize(&resolved).unwrap_or(resolved)
}

fn component_key(component: Component<'_>) -> String {
    let text = component.as_os_str().to_string_lossy();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// What `path.relative(base, target)` gives when `target` is at or inside `base`, with `/`
/// separators ("" for the same path); `None` otherwise, and also when the relative text starts with
/// two dots (omp's rule, verbatim, which a name like `..foo` trips).
pub(super) fn within(base: &Path, target: &Path) -> Option<String> {
    let mut target_parts = target.components();
    for part in base.components() {
        if component_key(part) != component_key(target_parts.next()?) {
            return None;
        }
    }
    let rest: Vec<String> = target_parts
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    if rest.first().is_some_and(|first| first.starts_with("..")) {
        return None;
    }
    Some(rest.join("/"))
}

fn encode_relative_dir_name(prefix: &str, relative: &str) -> String {
    let encoded = relative.replace(['/', '\\', ':'], "-");
    if encoded.is_empty() {
        prefix.to_owned()
    } else if prefix.ends_with('-') {
        format!("{prefix}{encoded}")
    } else {
        format!("{prefix}-{encoded}")
    }
}

/// The directory name omp gives `cwd`. The temp root is checked first, then home, then the
/// absolute fallback, matching omp's scope order.
#[must_use]
pub fn omp_session_dir_name(
    fs: &impl FileStore,
    cwd: &Path,
    temp_root: &Path,
    home: &Path,
) -> String {
    let canonical_cwd = canonical_path(fs, cwd);
    if let Some(relative) = within(&canonical_path(fs, temp_root), &canonical_cwd) {
        return encode_relative_dir_name("-tmp", &relative);
    }
    if let Some(relative) = within(&canonical_path(fs, home), &canonical_cwd) {
        return encode_relative_dir_name("-", &relative);
    }
    let text = canonical_cwd.to_string_lossy();
    let without_root = text.strip_prefix(['/', '\\']).unwrap_or(&text);
    format!("--{}--", without_root.replace(['/', '\\', ':'], "-"))
}

/// The directory omp uses for `folder`'s sessions, read-only: looking a folder up never creates,
/// migrates or moves a directory.
#[must_use]
pub fn omp_session_dir_for_folder(
    fs: &impl FileStore,
    folder: &Path,
    root: &Path,
    temp_root: &Path,
    home: &Path,
) -> PathBuf {
    root.join(omp_session_dir_name(fs, folder, temp_root, home))
}

/// Key for comparing two session file paths: resolved, and case-folded on Windows.
#[must_use]
pub fn comparable_omp_path(file: &Path) -> String {
    let resolved = lexical_resolve(None, file).to_string_lossy().into_owned();
    if cfg!(windows) {
        resolved.to_lowercase()
    } else {
        resolved
    }
}
