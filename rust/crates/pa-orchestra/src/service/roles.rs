//! The user's own roles, `<name>.md` files: read at each start and never changed. A worker named
//! after one is given its words. Its header is left out: what it asks of the program (tools,
//! permissions, hooks) stays with the app's own guard.

use std::path::Path;

use crate::conductor::Conductor;

/// Roles offered to a project.
const MAX_ROLES: usize = 40;
/// Words of one role; the rest is left out.
const MAX_WORDS: usize = 8000;
const YOUR_ROLE: &str = "Vai của bạn (tệp vai của người dùng)";
const ROLES: &str = "Vai người dùng có sẵn: khi hợp việc, đặt tên thợ đúng tên vai";

/// What a role file says below its header.
fn words(text: &str) -> &str {
    let body = text
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map_or(text, |(_, body)| body);
    body.trim()
}

fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let files = entries.filter_map(|entry| entry.ok().map(|entry| entry.path()));
    let roles = files.filter(|path| path.extension().is_some_and(|e| e == "md"));
    let mut names: Vec<String> = roles
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    names.truncate(MAX_ROLES);
    names
}

/// What `conductor` is told about roles: a worker its own, a project the names there are.
pub(super) fn told(folder: &Path, conductor: &Conductor) -> String {
    let roles = names(folder);
    if conductor.is_worker() {
        // Those of one name have the same role.
        let name = crate::conductor::family(conductor.name());
        let role = roles.iter().find(|role| role.eq_ignore_ascii_case(name));
        let text = role.and_then(|role| {
            let file = folder.join(format!("{role}.md"));
            std::fs::read_to_string(file).ok()
        });
        let Some(text) = text else {
            return String::new();
        };
        let said: String = words(&text).chars().take(MAX_WORDS).collect();
        return format!("\n\n# {YOUR_ROLE}\n{said}");
    }
    if conductor.role().is_some() || roles.is_empty() {
        return String::new();
    }
    format!("\n\n# {ROLES}\n{}", roles.join(", "))
}
