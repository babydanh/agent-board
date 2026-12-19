//! Port of `server/src/company/workItems/agentCatalog.ts` and `folderRepos.ts` (tests:
//! `server/__tests__/agentCatalog.test.ts` and `folderRepos.test.ts`, ported in `catalog_tests.rs`):
//! the omp subagents a squad work item may name, and the git repos and worktrees under a company
//! folder. The rules are pure; disk access goes through the `AgentFileSource` and `RepoScanSource`
//! traits, whose `Fs*` implementations use `std::fs` with the directories the caller passes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use pa_protocol::messages::{OmpAgentInfo, OmpAgentInfoSource};

use super::js::{cmp_utf16, js_trim, js_trim_end, node_basename, node_join, node_normalize};

/// `BUNDLED_AGENTS`: the agents shipped with omp, as their bundled frontmatter describes them.
#[must_use]
pub fn bundled_agents() -> Vec<OmpAgentInfo> {
    [
        ("task", "Worker agent: delegated tasks.", false),
        (
            "scout",
            "MUST be used for exploratory codebase research, rapid code analysis, and broad pattern searches. Fast read-only scout returning compressed context for handoff.",
            true,
        ),
        ("reviewer", "Code review specialist for quality/security analysis", true),
        (
            "security-reviewer",
            "Read-only security specialist for evidence-backed repository vulnerability discovery",
            true,
        ),
        ("sonic", "Low-reasoning agent for strictly mechanical updates or data collection only", false),
    ]
    .into_iter()
    .map(|(name, description, read_only)| OmpAgentInfo {
        name: name.to_owned(),
        description: description.to_owned(),
        read_only,
        source: OmpAgentInfoSource::Bundled,
    })
    .collect()
}

/// Where the catalog reads agent files from.
pub trait AgentFileSource {
    /// Absolute paths of the `*.md` files directly inside `dir`; empty when `dir` is missing.
    ///
    /// # Errors
    ///
    /// Why the directory could not be listed; the catalog then skips the layer.
    fn list_markdown(&self, dir: &str) -> Result<Vec<String>, String>;

    /// The full text of one file.
    ///
    /// # Errors
    ///
    /// Why the file could not be read; the catalog then skips the file.
    fn read(&self, file: &str) -> Result<String, String>;
}

/// Reads agent files from the real disk. A missing or unreadable directory lists as empty.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsAgentFileSource;

impl AgentFileSource for FsAgentFileSource {
    fn list_markdown(&self, dir: &str) -> Result<Vec<String>, String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Ok(Vec::new());
        };
        // Node's `endsWith('.md')` is case-sensitive too.
        #[expect(
            clippy::case_sensitive_file_extension_comparisons,
            reason = "parity with Node's endsWith('.md')"
        )]
        let files = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_file() || kind.is_symlink())
            })
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".md"))
            .map(|name| node_join(&[dir, &name]))
            .collect();
        Ok(files)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "task 3.7: the catalog's disk source reads agent files with std::fs"
    )]
    fn read(&self, file: &str) -> Result<String, String> {
        std::fs::read(file)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .map_err(|error| error.to_string())
    }
}

/// What an agent file's frontmatter says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedAgentFile {
    /// The frontmatter `name`, when set and non-empty.
    pub name: Option<String>,
    /// The frontmatter `description`; empty when absent.
    pub description: String,
    /// The frontmatter `tools` list; `None` when none is declared.
    pub tools: Option<Vec<String>>,
}

const FRONTMATTER_FENCE: &str = "---";

/// `TOP_LEVEL_KEY` (`/^([A-Za-z_][\\w-]*)\\s*:\\s*(.*)$/`): a top-level `key: value` line.
fn top_level_key(line: &str) -> Option<(&str, &str)> {
    let first = line.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let key_end = line
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
        .unwrap_or(line.len());
    let (key, rest) = line.split_at(key_end);
    let rest = rest.trim_start_matches(|ch: char| {
        super::js::is_js_space(ch) || super::js::is_line_terminator(ch)
    });
    let value = rest.strip_prefix(':')?;
    let value = value.trim_start_matches(|ch: char| {
        super::js::is_js_space(ch) || super::js::is_line_terminator(ch)
    });
    // `(.*)$`: the value runs to the end of the line; a line terminator inside it fails the match.
    if value.contains(super::js::is_line_terminator) {
        return None;
    }
    Some((key, value))
}

/// `LIST_ITEM` (`/^\\s*-(?:\\s+(.*))?$/`): one YAML block-list item, with its value.
fn list_item(line: &str) -> Option<&str> {
    let is_space = |ch: char| super::js::is_js_space(ch) || super::js::is_line_terminator(ch);
    let rest = line.trim_start_matches(is_space).strip_prefix('-')?;
    if rest.is_empty() {
        return Some("");
    }
    let value = rest.trim_start_matches(is_space);
    if value.len() == rest.len() || value.contains(super::js::is_line_terminator) {
        return None;
    }
    Some(value)
}

/// Removes one pair of matching quotes around a trimmed value.
fn unquote(raw: &str) -> String {
    let value = js_trim(raw);
    let quoted = value.chars().count() >= 2
        && ['"', '\'']
            .into_iter()
            .any(|quote| value.starts_with(quote) && value.ends_with(quote));
    if quoted {
        value[1..value.len() - 1].to_owned()
    } else {
        value.to_owned()
    }
}

/// Splits an inline list such as `read, grep` or `[read, grep]` into its items.
fn split_inline_list(raw: &str) -> Vec<String> {
    let trimmed = js_trim(raw);
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .filter(|inner| !inner.contains(super::js::is_line_terminator))
        .unwrap_or(trimmed);
    inner
        .split(',')
        .map(unquote)
        .filter(|item| !item.is_empty())
        .collect()
}

/// Reads the YAML frontmatter of an agent file: the block between leading `---` lines. Only
/// `name`, `description` and `tools` matter; a file without a closed block yields nothing.
#[must_use]
pub fn parse_agent_file(text: &str) -> ParsedAgentFile {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.split('\n').map(js_trim_end).collect();
    let close = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| **line == FRONTMATTER_FENCE)
        .map(|(index, _)| index);
    let (Some(&FRONTMATTER_FENCE), Some(close)) = (lines.first(), close) else {
        return ParsedAgentFile::default();
    };
    let mut parsed = ParsedAgentFile::default();
    let mut tools: Vec<String> = Vec::new();
    let mut in_tools_block = false;
    for line in lines[1..close].iter().filter(|line| !line.is_empty()) {
        if in_tools_block {
            if let Some(item) = list_item(line) {
                let value = unquote(item);
                if !value.is_empty() {
                    tools.push(value);
                }
                continue;
            }
            in_tools_block = false;
        }
        let Some((key, raw)) = top_level_key(line) else {
            continue;
        };
        match key {
            "name" => {
                let value = unquote(raw);
                if !value.is_empty() {
                    parsed.name = Some(value);
                }
            }
            "description" => parsed.description = unquote(raw),
            "tools" => {
                in_tools_block = js_trim(raw).is_empty();
                tools.extend(split_inline_list(raw));
            }
            _ => {}
        }
    }
    parsed.tools = (!tools.is_empty()).then_some(tools);
    parsed
}

/// True when `name` is a usable agent name (`/^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/`).
#[must_use]
pub fn is_valid_agent_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        && name.len() <= 64
}

/// Whether an agent is read-only. Known read-only names always are. Otherwise an agent that
/// declares tools, none of them `edit`, `write` or `bash`, is; one that declares none is not.
#[must_use]
pub fn agent_is_read_only(name: &str, tools: Option<&[String]>) -> bool {
    if matches!(name, "scout" | "reviewer" | "security-reviewer") {
        return true;
    }
    tools.is_some_and(|tools| {
        !tools
            .iter()
            .any(|tool| matches!(tool.as_str(), "edit" | "write" | "bash"))
    })
}

/// Where the catalog looks for agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCatalogOptions {
    /// The user's home directory; user agents live under `<home_dir>/.omp/agent/agents`.
    pub home_dir: String,
    /// The company folder root; its agents live under `<folder_root>/.omp/agents`.
    pub folder_root: String,
    /// Git repos and worktrees under the folder root, in precedence order.
    pub repos: Vec<String>,
}

/// Loads every agent the folder can use, one entry per name, sorted by name. Project layers come
/// first (folder root, then each repo), then user agents, then the bundled agents; the first
/// occurrence of a name wins. Invalid names, and files that cannot be listed or read, are skipped.
#[must_use]
pub fn load_agent_catalog(
    options: &AgentCatalogOptions,
    files: &dyn AgentFileSource,
) -> Vec<OmpAgentInfo> {
    let mut by_name: HashMap<String, OmpAgentInfo> = HashMap::new();
    for (dir, source) in agent_layers(options) {
        for agent in read_layer(files, &dir, source) {
            by_name.entry(agent.name.clone()).or_insert(agent);
        }
    }
    for agent in bundled_agents() {
        by_name.entry(agent.name.clone()).or_insert(agent);
    }
    let mut catalog: Vec<OmpAgentInfo> = by_name.into_values().collect();
    catalog.sort_by(|a, b| cmp_utf16(&a.name, &b.name));
    catalog
}

/// The agent with exactly this name, if the catalog has one.
#[must_use]
pub fn find_agent<'a>(catalog: &'a [OmpAgentInfo], name: &str) -> Option<&'a OmpAgentInfo> {
    catalog.iter().find(|agent| agent.name == name)
}

fn agent_layers(options: &AgentCatalogOptions) -> Vec<(String, OmpAgentInfoSource)> {
    // Repeats drop out, including a repo that is the folder root itself.
    let mut seen: HashSet<String> = HashSet::new();
    let mut layers: Vec<(String, OmpAgentInfoSource)> = std::iter::once(&options.folder_root)
        .chain(&options.repos)
        .map(|root| node_join(&[root, ".omp", "agents"]))
        .filter(|dir| seen.insert(dir.clone()))
        .map(|dir| (dir, OmpAgentInfoSource::Project))
        .collect();
    layers.push((
        node_join(&[&options.home_dir, ".omp", "agent", "agents"]),
        OmpAgentInfoSource::User,
    ));
    layers
}

/// The valid agents one layer defines, in file-name order. A repeated name stays in the list.
fn read_layer(
    files: &dyn AgentFileSource,
    dir: &str,
    source: OmpAgentInfoSource,
) -> Vec<OmpAgentInfo> {
    let mut listed = files.list_markdown(dir).unwrap_or_default();
    listed.sort_by(|a, b| cmp_utf16(node_basename(a, None), node_basename(b, None)));
    listed
        .iter()
        .filter_map(|file| {
            let text = files.read(file).ok()?;
            let parsed = parse_agent_file(&text);
            let name = parsed
                .name
                .clone()
                .unwrap_or_else(|| node_basename(file, Some(".md")).to_owned());
            is_valid_agent_name(&name).then(|| OmpAgentInfo {
                read_only: agent_is_read_only(&name, parsed.tools.as_deref()),
                name,
                description: parsed.description,
                source,
            })
        })
        .collect()
}

/// The directory probes the repo scan needs. Every method answers; none fails.
pub trait RepoScanSource {
    /// Absolute child directory paths of `dir`; empty when `dir` cannot be read.
    fn list_directories(&self, dir: &str) -> Vec<String>;
    /// True when `dir` has a `.git` entry, as a directory or as a file.
    fn has_git_entry(&self, dir: &str) -> bool;
    /// The real path of `candidate`, or its normalized path when the real path cannot be read.
    fn canonical(&self, candidate: &str) -> String;
}

/// Scans the real disk. Symbolic-linked directories are not followed.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsRepoScanSource;

impl RepoScanSource for FsRepoScanSource {
    fn list_directories(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| node_join(&[dir, &entry.file_name().to_string_lossy()]))
            .collect()
    }

    fn has_git_entry(&self, dir: &str) -> bool {
        Path::new(&node_join(&[dir, ".git"])).exists()
    }

    fn canonical(&self, candidate: &str) -> String {
        match std::fs::canonicalize(candidate) {
            Ok(real) => strip_verbatim(&real.to_string_lossy()),
            Err(_) => node_normalize(candidate),
        }
    }
}

/// Drops the `\\\\?\\` prefix Windows `canonicalize` adds, so the path reads as Node's `realpath`.
fn strip_verbatim(path: &str) -> String {
    if let Some(unc) = path.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{unc}");
    }
    path.strip_prefix("\\\\?\\").unwrap_or(path).to_owned()
}

const DEFAULT_MAX_DEPTH: usize = 3;
const MAX_REPOS: usize = 200;

/// Whether the scan descends into a directory: not `node_modules`, and no dot-directory but `.worktrees`.
fn is_scanned_directory(dir: &str) -> bool {
    let name = node_basename(dir, None);
    name != "node_modules" && (!name.starts_with('.') || name == ".worktrees")
}

/// Lists the repos and worktrees under `folder_root`, as canonical paths, sorted ascending, at most
/// 200. The scan is breadth-first, `max_depth` (default 3) levels below the root; it keeps descending
/// into repos so their `.worktrees` checkouts are found.
#[must_use]
pub fn list_folder_repos(
    folder_root: &str,
    source: &dyn RepoScanSource,
    max_depth: Option<usize>,
) -> Vec<String> {
    let max_depth = max_depth.unwrap_or(DEFAULT_MAX_DEPTH);
    let mut repos: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut level: Vec<String> = vec![folder_root.to_owned()];
    let mut depth = 0;
    while depth <= max_depth && !level.is_empty() {
        let mut next: Vec<String> = Vec::new();
        for dir in &level {
            if source.has_git_entry(dir) {
                let canonical = source.canonical(dir);
                if seen.insert(canonical.clone()) {
                    repos.push(canonical);
                }
            }
            if depth < max_depth {
                next.extend(
                    source
                        .list_directories(dir)
                        .into_iter()
                        .filter(|child| is_scanned_directory(child)),
                );
            }
        }
        level = next;
        depth += 1;
    }
    repos.sort_by(|a, b| cmp_utf16(a, b));
    repos.truncate(MAX_REPOS);
    repos
}
