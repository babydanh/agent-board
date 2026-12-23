//! Claude Code's `skills/<name>/SKILL.md` and `commands/**/<name>.md`.

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use pa_orchestra::contract::library::{Item, ItemKind, Source};

/// Enough for a front matter and the first line.
const HEAD_BYTES: usize = 8 * 1024;
/// Folders below `commands` that are looked into.
const MAX_DEPTH: usize = 3;
/// Entries of one folder; a folder with more is not a library.
const MAX_ENTRIES: usize = 500;
const DESCRIPTION_CHARS: usize = 160;

pub(super) struct Entry {
    pub(super) item: Item,
    pub(super) path: PathBuf,
}

/// Where one set of entries comes from.
struct Origin {
    source: Source,
    /// In every item id, so that `library.read` finds the folder again.
    tag: String,
    /// A project's files must stay inside it: a repository must not make the app show others.
    inside: Option<PathBuf>,
}

impl Origin {
    fn holds(&self, path: &Path) -> bool {
        let Some(inside) = &self.inside else {
            return true;
        };
        path.canonicalize()
            .is_ok_and(|real| real.starts_with(inside))
    }
}

/// The project's entries first, then the user's; each by name. `user` is a tag and a config folder.
pub(super) fn entries(user: (String, PathBuf), project: Option<(String, PathBuf)>) -> Vec<Entry> {
    let mut found = Vec::new();
    if let Some((id, folder)) = project
        && let Ok(inside) = folder.canonicalize()
    {
        let origin = Origin {
            source: Source::Project,
            tag: format!("project:{id}"),
            inside: Some(inside),
        };
        collect(&folder.join(".claude"), &origin, &mut found);
    }
    let origin = Origin {
        source: Source::User,
        tag: user.0,
        inside: None,
    };
    collect(&user.1, &origin, &mut found);
    found.sort_by(|a, b| {
        let key = |e: &Entry| (e.item.source != Source::Project, e.item.name.clone());
        key(a).cmp(&key(b))
    });
    found
}

/// The tag of what the account of a conductor has.
pub(super) fn account_tag(conductor: &str) -> String {
    format!("account:{conductor}")
}

/// The conductor an item's id names.
pub(super) fn conductor_of(item_id: &str) -> Option<&str> {
    let (tag, rest) = item_id.split_once(':')?;
    let named = matches!(tag, "project" | "account");
    rest.split(':').next().filter(|_| named)
}

fn collect(base: &Path, origin: &Origin, found: &mut Vec<Entry>) {
    for folder in children(&base.join("skills")) {
        let name = folder.file_name().and_then(|name| name.to_str());
        let file = folder.join("SKILL.md");
        if let Some(name) = name {
            found.extend(entry(origin, ItemKind::Skill, name, file));
        }
    }
    commands(&base.join("commands"), "", origin, MAX_DEPTH, found);
}

/// A prompt in a subfolder is called `folder:name`, as Claude Code calls it.
fn commands(folder: &Path, prefix: &str, origin: &Origin, depth: usize, found: &mut Vec<Entry>) {
    // A project's folder may be a link out of it.
    if !origin.holds(folder) {
        return;
    }
    for path in children(folder) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        // A link of a project can also lead in circles: its folders are not walked.
        let linked = origin.inside.is_some() && path.is_symlink();
        if path.is_dir() {
            if depth == 0 || linked {
                continue;
            }
            let prefix = format!("{prefix}{name}:");
            commands(&path, &prefix, origin, depth - 1, found);
        } else if let Some(stem) = name.strip_suffix(".md") {
            let name = format!("{prefix}{stem}");
            found.extend(entry(origin, ItemKind::Prompt, &name, path));
        }
    }
}

fn children(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let read = fs::read_dir(folder).into_iter().flatten();
    read.take(MAX_ENTRIES).filter_map(|e| Some(e.ok()?.path()))
}

fn entry(origin: &Origin, kind: ItemKind, name: &str, path: PathBuf) -> Option<Entry> {
    // A name with a space could not be typed after "/".
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    if !origin.holds(&path) {
        return None;
    }
    let (text, _) = head(&path, HEAD_BYTES)?;
    let word = match kind {
        ItemKind::Skill => "skill",
        ItemKind::Prompt => "prompt",
    };
    let item = Item {
        item_id: format!("{}:{word}:{name}", origin.tag),
        kind,
        name: name.to_owned(),
        description: description(&text),
        source: origin.source,
    };
    Some(Entry { item, path })
}

/// The first `max` bytes of a file as text, and whether there is more.
pub(super) fn head(path: &Path, max: usize) -> Option<(String, bool)> {
    // Not a pipe or a device: reading one could wait for ever.
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(max as u64 + 1).read_to_end(&mut bytes).ok()?;
    let more = bytes.len() > max;
    bytes.truncate(max);
    Some((String::from_utf8_lossy(&bytes).into_owned(), more))
}

/// `description:` of the front matter, else the first line of the text.
fn description(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}');
    let (front, body) = text
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .unwrap_or(("", text));
    let mut lines = front.lines();
    let written = lines.find_map(|line| line.strip_prefix("description:"));
    let written = written.map_or("", str::trim);
    // A folded value goes on in the indented lines below.
    let said = if matches!(written, "" | ">" | ">-" | "|" | "|-") {
        let folded = lines.take_while(|line| line.starts_with([' ', '\t']));
        folded.map(str::trim).collect::<Vec<_>>().join(" ")
    } else {
        written.to_owned()
    };
    let said = if said.is_empty() {
        let mut first = body.lines().map(|line| line.trim_matches(['#', ' ', '\r']));
        let first = first.find(|line| !line.is_empty());
        first.unwrap_or_default().to_owned()
    } else {
        said
    };
    let said = said.trim().trim_matches(['"', '\'']);
    said.chars().take(DESCRIPTION_CHARS).collect()
}
