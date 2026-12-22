//! The skills page and the skill-mode write (port of `server/src/library/skills.ts`): skills found in
//! the omp, Claude, agents and agy folders and in enabled Claude plugins, grouped by name.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::claude_settings;
use super::error::LibraryError;
use super::jsre::{
    DOT, WS, ends_with_newline, is_js_space, locale_compare, re, split_lines, trim_js, unquote,
};
use super::ojson::Json;
use super::paths;

const PREVIEW_LIMIT_BYTES: usize = 64 * 1024;
/// `TOOL_ORDER`.
const TOOL_ORDER: [&str; 4] = ["omp", "claude", "agents", "agy"];

static FRONTMATTER: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^---[{WS}]*\r?\n((?s:.*?))\r?\n---(?:[{WS}]|$)")));
static FIELD: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^([A-Za-z][A-Za-z0-9_-]*):(?:[{WS}]*({DOT}*))?$")));
static CONTINUATION: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^[{WS}]+([^{WS}]{DOT}*)?$")));
static SKILLS_HEADER: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^skills:[{WS}]*(?:#{DOT}*)?$")));
static IGNORED_HEADER: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^  ignoredSkills:[{WS}]*(?:#{DOT}*)?$")));
static IGNORED_INLINE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"^  ignoredSkills:[{WS}]*\[({DOT}*)\][{WS}]*(?:#{DOT}*)?$"
    ))
});
static ITEM_LINE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^[{WS}]{{4,}}-[{WS}]*")));
static ITEM_BULLET: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^[{WS}]+-[{WS}]*")));
static ITEM_COMMENT: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"[{WS}]+#{DOT}*$")));
static OTHER_KEY: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^  [^{WS}-]")));

/// The name and description of a `SKILL.md` frontmatter.
#[derive(Debug, Default)]
pub(crate) struct Frontmatter {
    /// `name:`, when present and not blank.
    pub(crate) name: Option<String>,
    /// `description:`, joined the way the page shows it.
    pub(crate) description: String,
}

#[derive(Clone, Copy, PartialEq)]
enum BlockStyle {
    Literal,
    Fold,
}

/// `parseFrontmatter`.
pub(crate) fn parse_frontmatter(content: &str) -> Frontmatter {
    let Some(block) = FRONTMATTER.captures(content).and_then(|caps| caps.get(1)) else {
        return Frontmatter::default();
    };
    let mut name: Option<String> = None;
    let mut description = String::new();
    let mut style: Option<BlockStyle> = None;
    let mut reading = false;
    let mut quoted: Option<char> = None;
    let mut block_lines: Vec<String> = Vec::new();
    for line in split_lines(block.as_str()) {
        if let Some(field) = FIELD.captures(line) {
            if reading {
                break;
            }
            let value = trim_js(field.get(2).map_or("", |m| m.as_str()));
            match &field[1] {
                "name" => name = Some(unquote(value).to_owned()),
                "description" => {
                    reading = true;
                    match value {
                        "|" | "|-" | "|+" => style = Some(BlockStyle::Literal),
                        ">" | ">-" => style = Some(BlockStyle::Fold),
                        _ => {
                            let open = value.chars().next().filter(|c| matches!(c, '"' | '\''));
                            if let Some(quote) = open {
                                let closed = value.ends_with(quote);
                                description = match (closed, value.len()) {
                                    (true, 1) => String::new(),
                                    (true, len) => value[1..len - 1].to_owned(),
                                    (false, _) => value[1..].to_owned(),
                                };
                                quoted = (!(closed && value.len() > 1)).then_some(quote);
                            } else {
                                value.clone_into(&mut description);
                            }
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if !reading {
            continue;
        }
        let continuation = CONTINUATION.captures(line);
        let part = continuation
            .as_ref()
            .and_then(|caps| caps.get(1))
            .map(|m| m.as_str());
        if style.is_some() {
            if continuation.is_some() {
                block_lines.push(part.unwrap_or("").to_owned());
            }
            continue;
        }
        if let Some(quote) = quoted {
            let text = part.unwrap_or_else(|| trim_js(line));
            let text = text.strip_suffix(['"', '\'']).unwrap_or(text);
            if !description.is_empty() {
                description.push(' ');
            }
            description.push_str(text);
            if line.trim_end_matches(is_js_space).ends_with(quote) {
                quoted = None;
            }
        }
    }
    if let Some(style) = style {
        let separator = if style == BlockStyle::Fold { " " } else { "\n" };
        description = block_lines.join(separator);
    }
    Frontmatter {
        name: name
            .map(|text| trim_js(&text).to_owned())
            .filter(|text| !text.is_empty()),
        description: trim_js(&description).to_owned(),
    }
}

/// `readIgnoredSkillPatterns` on the text of omp's `config.yml`.
pub(crate) fn parse_ignored_patterns(content: &str) -> Vec<String> {
    let mut in_skills = false;
    let mut in_ignored = false;
    let mut patterns = Vec::new();
    for line in split_lines(content) {
        if SKILLS_HEADER.is_match(line) {
            in_skills = true;
            in_ignored = false;
            continue;
        }
        if in_skills && IGNORED_HEADER.is_match(line) {
            in_ignored = true;
            continue;
        }
        if let Some(inline) = in_skills.then(|| IGNORED_INLINE.captures(line)).flatten() {
            let list = inline.get(1).map_or("", |m| m.as_str());
            patterns.extend(
                list.split(',')
                    .map(|value| unquote(trim_js(value)).to_owned())
                    .filter(|value| !value.is_empty()),
            );
            in_ignored = false;
            continue;
        }
        if in_ignored && ITEM_LINE.is_match(line) {
            let without_bullet = ITEM_BULLET.replace(line, "");
            let without_comment = ITEM_COMMENT.replace(&without_bullet, "");
            let value = unquote(trim_js(&without_comment));
            if !value.is_empty() {
                patterns.push(value.to_owned());
            }
            continue;
        }
        let starts_with_space = line.chars().next().is_some_and(is_js_space);
        if in_skills && !trim_js(line).is_empty() && !starts_with_space {
            in_skills = false;
        }
        let starts_with_text = line.chars().next().is_some_and(|c| !is_js_space(c));
        if in_ignored && (starts_with_text || OTHER_KEY.is_match(line)) {
            in_ignored = false;
        }
    }
    patterns
}

/// `isIgnoredSkill`: whether an ignore glob of omp's config hides this source.
pub(crate) fn is_ignored(patterns: &[String], tool: &str, name: &str) -> bool {
    if tool != "omp" && tool != "agents" {
        return false;
    }
    let names: Vec<String> = if tool == "agents" {
        vec![name.to_owned(), format!("agents/{name}")]
    } else {
        vec![name.to_owned()]
    };
    patterns.iter().any(|pattern| {
        let mut body = String::from("(?i)^");
        for character in pattern.chars() {
            match character {
                '*' => {
                    body.push_str(DOT);
                    body.push('*');
                }
                '?' => body.push_str(DOT),
                other => body.push_str(&regex::escape(&other.to_string())),
            }
        }
        body.push('$');
        Regex::new(&body).is_ok_and(|regex| names.iter().any(|candidate| regex.is_match(candidate)))
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// `stableId`.
pub(crate) fn stable_id(name: &str) -> String {
    sha256_hex(trim_js(name).to_lowercase().as_bytes())[..24].to_owned()
}

struct Source {
    name: String,
    description: String,
    tool: &'static str,
    path: String,
    location: String,
    size_bytes: u64,
    content_hash: String,
    line_count: usize,
    #[expect(clippy::struct_field_names, reason = "mirrors Node's sourceId")]
    source_id: String,
    kind: Option<&'static str>,
    plugin: Option<String>,
}

/// `listSkillFiles`: the `<root>/<name>/SKILL.md` files of one folder.
fn list_skill_files(
    root: &str,
    tool: &'static str,
    location: &str,
    plugin: Option<&str>,
    kind: Option<&'static str>,
) -> Vec<Source> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let skill_path = paths::join(root, &[&entry.file_name().to_string_lossy(), "SKILL.md"]);
        let Ok(meta) = fs::metadata(&skill_path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(bytes) = fs::read(&skill_path) else {
            continue;
        };
        let content = String::from_utf8_lossy(&bytes);
        let parsed = parse_frontmatter(&content);
        let line_count = if content.is_empty() {
            0
        } else {
            split_lines(&content).len() - usize::from(ends_with_newline(&content))
        };
        found.push(Source {
            name: parsed
                .name
                .unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned()),
            description: parsed.description,
            tool,
            location: location.to_owned(),
            size_bytes: meta.len(),
            content_hash: sha256_hex(content.as_bytes()),
            line_count,
            source_id: sha256_hex(format!("{tool}\0{skill_path}").as_bytes())[..24].to_owned(),
            path: skill_path,
            kind,
            plugin: plugin.map(str::to_owned),
        });
    }
    found
}

/// `listSyncedClaudeSkillFiles`: skills synced from Claude.ai, one folder per account.
fn list_synced_skill_files(root: &str) -> Vec<Source> {
    let Ok(accounts) = fs::read_dir(root) else {
        return Vec::new();
    };
    accounts
        .flatten()
        .filter(|account| account.file_type().is_ok_and(|kind| kind.is_dir()))
        .flat_map(|account| {
            let folder = paths::join(root, &[&account.file_name().to_string_lossy()]);
            list_skill_files(
                &folder,
                "claude",
                "Claude.ai sync",
                None,
                Some("claude-ai-sync"),
            )
        })
        .collect()
}

/// `readJson`: the parsed file, or an empty object when it is missing, broken or not an object.
fn read_json(path: &str) -> Json {
    let parsed = fs::read(path)
        .ok()
        .and_then(|bytes| Json::parse(&String::from_utf8_lossy(&bytes)).ok());
    parsed
        .filter(Json::is_record)
        .unwrap_or(Json::Obj(Vec::new()))
}

/// `modeForSkill`.
fn mode_for_skill(overrides: &Json, name: &str, plugin: Option<&str>) -> &'static str {
    let keys: Vec<String> = plugin.map_or_else(
        || vec![name.to_owned()],
        |p| vec![format!("{p}:{name}"), name.to_owned()],
    );
    for key in keys {
        let mode = match overrides.get(&key) {
            Some(Json::Str(text)) => Some(text.as_str()),
            Some(value @ Json::Obj(_)) => [value.get("mode"), value.get("type")]
                .into_iter()
                .flatten()
                .find(|candidate| **candidate != Json::Null)
                .and_then(Json::as_str),
            _ => None,
        };
        match mode {
            Some("name-only") => return "name-only",
            Some("user-invocable-only") => return "user-invocable-only",
            Some("off") => return "off",
            Some("on") => return "on",
            _ => {}
        }
    }
    "on"
}

/// `installedPluginVersions`.
fn installed_plugin_versions(installed: &Json, plugin_key: &str) -> Option<Vec<String>> {
    let plugins = installed
        .get("plugins")
        .filter(|value| value.is_record())
        .unwrap_or(installed);
    let entries = plugins.get(plugin_key)?.as_array()?;
    Some(
        entries
            .iter()
            .filter_map(|entry| {
                if let Some(version) = entry.get("version").and_then(Json::as_str) {
                    return Some(version.to_owned());
                }
                entry
                    .get("installPath")
                    .and_then(Json::as_str)
                    .map(paths::basename)
            })
            .collect(),
    )
}

/// What one scan of the skill folders found.
#[derive(Debug)]
pub(crate) struct Scan {
    /// The grouped skills, as the page shows them.
    pub(crate) skills: Vec<Value>,
    /// Preview file by `id` and by `id:sourceId`.
    pub(crate) paths: HashMap<String, String>,
    /// Why part of the sources could not be read, if so.
    pub(crate) reason: Option<String>,
}

fn tool_rank(tool: &str) -> usize {
    TOOL_ORDER
        .iter()
        .position(|candidate| *candidate == tool)
        .unwrap_or(usize::MAX)
}

fn display_tool(tool: &'static str) -> &'static str {
    if tool == "agents" { "omp" } else { tool }
}

fn plugin_sources(claude_dir: &str, settings: &Json, installed: &Json) -> Vec<Source> {
    let mut sources = Vec::new();
    let cache_root = paths::join(claude_dir, &["plugins", "cache"]);
    let Some(enabled) = settings.get("enabledPlugins") else {
        return sources;
    };
    for (plugin_key, value) in enabled.entries() {
        if *value != Json::Bool(true) {
            continue;
        }
        let mut parts = plugin_key.split('@');
        let (Some(plugin), Some(marketplace)) = (parts.next(), parts.next()) else {
            continue;
        };
        if plugin.is_empty() || marketplace.is_empty() {
            continue;
        }
        let plugin_root = paths::join(&cache_root, &[marketplace, plugin]);
        let versions = installed_plugin_versions(installed, plugin_key).unwrap_or_else(|| {
            fs::read_dir(&plugin_root).map_or_else(
                |_| Vec::new(),
                |entries| {
                    entries
                        .flatten()
                        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect()
                },
            )
        });
        for version in versions {
            let folder = paths::join(&plugin_root, &[&version, "skills"]);
            let location = format!("Claude plugin:{plugin}");
            sources.extend(list_skill_files(
                &folder,
                "claude",
                &location,
                Some(plugin),
                None,
            ));
        }
    }
    sources
}

/// `scanSkills(home)`.
pub(crate) fn scan(home: &str) -> Scan {
    let claude_dir = paths::join(home, &[".claude"]);
    let roots = [
        paths::join(home, &[".omp", "agent", "skills"]),
        paths::join(&claude_dir, &["skills"]),
        paths::join(home, &[".agents", "skills"]),
        paths::join(home, &[".agent", "skills"]),
        paths::join(home, &[".gemini", "antigravity-cli", "skills"]),
        paths::join(home, &[".gemini", "config", "skills"]),
    ];
    let mut issues: Vec<&str> = Vec::new();
    if !roots.iter().any(|root| Path::new(root).exists()) {
        issues.push("Không tìm thấy thư mục skill của omp, Claude, agents hoặc agy.");
    }
    let settings_file = paths::join(&claude_dir, &["settings.json"]);
    if let Ok(bytes) = fs::read(&settings_file)
        && Json::parse(&String::from_utf8_lossy(&bytes)).is_err()
    {
        issues.push("Tệp cấu hình Claude không đọc được.");
    }
    let settings = read_json(&settings_file);
    let overrides = settings
        .get("skillOverrides")
        .cloned()
        .unwrap_or(Json::Obj(Vec::new()));
    let installed = read_json(&paths::join(
        &claude_dir,
        &["plugins", "installed_plugins.json"],
    ));
    let ignored = fs::read(paths::join(home, &[".omp", "agent", "config.yml"])).map_or_else(
        |_| Vec::new(),
        |bytes| parse_ignored_patterns(&String::from_utf8_lossy(&bytes)),
    );
    let mut sources: Vec<Source> = Vec::new();
    sources.extend(list_skill_files(
        &roots[0],
        "omp",
        ".omp/agent/skills",
        None,
        None,
    ));
    sources.extend(list_skill_files(
        &roots[1],
        "claude",
        ".claude/skills",
        None,
        None,
    ));
    sources.extend(list_skill_files(
        &roots[2],
        "agents",
        ".agents/skills",
        None,
        None,
    ));
    sources.extend(list_skill_files(
        &roots[3],
        "agents",
        ".agent/skills",
        None,
        None,
    ));
    sources.extend(list_skill_files(
        &roots[4],
        "agy",
        ".gemini/antigravity-cli/skills",
        None,
        None,
    ));
    sources.extend(list_skill_files(
        &roots[5],
        "agy",
        ".gemini/config/skills",
        None,
        None,
    ));
    sources.extend(list_synced_skill_files(&paths::join(
        &claude_dir,
        &["skills", "synced"],
    )));
    sources.extend(plugin_sources(&claude_dir, &settings, &installed));
    let (skills, paths_by_id) = group(sources, &ignored, &overrides);
    Scan {
        skills,
        paths: paths_by_id,
        reason: (!issues.is_empty()).then(|| issues.join(" ")),
    }
}

/// Groups the sources by name (and plugin) and builds each skill of the page.
fn group(
    sources: Vec<Source>,
    ignored: &[String],
    overrides: &Json,
) -> (Vec<Value>, HashMap<String, String>) {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<Source>> = HashMap::new();
    for source in sources {
        let name = trim_js(&source.name).to_lowercase();
        let key = source.plugin.as_ref().map_or_else(
            || name.clone(),
            |plugin| format!("plugin:{}:{name}", plugin.to_lowercase()),
        );
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(source);
    }
    let mut paths_by_id = HashMap::new();
    let mut skills: Vec<(String, String, Value)> = Vec::new();
    for key in order {
        let Some(members) = groups.remove(&key) else {
            continue;
        };
        let plugin = members.iter().find_map(|source| source.plugin.clone());
        let first_name = members[0].name.clone();
        let id = stable_id(&plugin.as_ref().map_or_else(
            || first_name.clone(),
            |p| format!("plugin:{p}:{first_name}"),
        ));
        let mut ordered: Vec<&Source> = members.iter().collect();
        ordered.sort_by_key(|source| tool_rank(source.tool));
        let is_hidden = |source: &Source| is_ignored(ignored, source.tool, &source.name);
        let active: Vec<&Source> = ordered
            .iter()
            .copied()
            .filter(|source| !is_hidden(source))
            .collect();
        let mut tools: Vec<&str> = Vec::new();
        for source in &active {
            let tool = display_tool(source.tool);
            if !tools.contains(&tool) {
                tools.push(tool);
            }
        }
        tools.sort_by_key(|tool| tool_rank(tool));
        let mut ignored_tools: Vec<&str> = Vec::new();
        for source in ordered.iter().filter(|source| is_hidden(source)) {
            let tool = display_tool(source.tool);
            if !tools.contains(&tool) && !ignored_tools.contains(&tool) {
                ignored_tools.push(tool);
            }
        }
        let claude_source = active.iter().find(|source| source.tool == "claude");
        let preferred = active.first().copied().unwrap_or(ordered[0]);
        let different = members
            .iter()
            .any(|source| source.content_hash != members[0].content_hash);
        let mut skill = json!({
            "id": id,
            "name": preferred.name,
            "description": preferred.description,
            "tools": tools,
            "claudeMode": claude_source.map_or("on", |_| mode_for_skill(overrides, &preferred.name, plugin.as_deref())),
            "sizeBytes": preferred.size_bytes,
            "preferredSourceId": preferred.source_id,
            "sources": ordered.iter().map(|source| {
                let mut entry = json!({
                    "id": source.source_id,
                    "tool": source.tool,
                    "location": source.location,
                    "contentHash": source.content_hash,
                    "lineCount": source.line_count,
                    "ignored": is_hidden(source),
                });
                if let Some(kind) = source.kind {
                    entry["kind"] = json!(kind);
                }
                entry
            }).collect::<Vec<_>>(),
            "ignoredTools": ignored_tools,
            "hasContentDifferences": different,
        });
        if let Some(first) = active.first() {
            skill["preferredSource"] = json!(first.tool);
        }
        if let Some(plugin) = &plugin {
            skill["plugin"] = json!(plugin);
        }
        paths_by_id.insert(id.clone(), preferred.path.clone());
        for source in &ordered {
            paths_by_id.insert(format!("{id}:{}", source.source_id), source.path.clone());
        }
        skills.push((preferred.name.clone(), plugin.unwrap_or_default(), skill));
    }
    skills.sort_by(|left, right| {
        locale_compare(&left.0, &right.0).then_with(|| locale_compare(&left.1, &right.1))
    });
    (
        skills.into_iter().map(|(_, _, skill)| skill).collect(),
        paths_by_id,
    )
}

/// A skill file as the preview shows it.
#[derive(Debug)]
pub(crate) struct Preview {
    /// The first 64 KiB of the file.
    pub(crate) content: String,
    /// Whether the file is longer than that.
    pub(crate) truncated: bool,
}

/// `previewSkillFromIndex`.
pub(crate) fn preview(
    paths: &HashMap<String, String>,
    id: &str,
    source_id: Option<&str>,
) -> Result<Preview, LibraryError> {
    let key = match source_id {
        Some(source) if !source.is_empty() => format!("{id}:{source}"),
        _ => id.to_owned(),
    };
    let path = paths
        .get(&key)
        .ok_or_else(|| LibraryError::user("Không tìm thấy skill để xem trước."))?;
    let bytes = fs::read(path)?;
    let truncated = bytes.len() > PREVIEW_LIMIT_BYTES;
    let shown = &bytes[..bytes.len().min(PREVIEW_LIMIT_BYTES)];
    Ok(Preview {
        content: String::from_utf8_lossy(shown).into_owned(),
        truncated,
    })
}

/// `SKILL_DIR_NAME`: a folder name of `~/.claude/skills` (no path separators, no `.` or `..`).
fn is_skill_dir_name(name: &str) -> bool {
    name != "."
        && name != ".."
        && (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// `setClaudeSkillMode`: writes `skillOverrides[name] = 'name-only'` for the user skills still fully
/// loaded (no entry, or `on`), so a deliberate `off` is never loosened. Returns the names that changed.
pub(crate) fn set_claude_skill_mode(
    home: &str,
    names: &[String],
) -> Result<Vec<String>, LibraryError> {
    let mut seen: Vec<&String> = Vec::new();
    for name in names {
        if !seen.contains(&name) {
            seen.push(name);
        }
    }
    let installed: Vec<String> = seen
        .into_iter()
        .filter(|name| is_skill_dir_name(name))
        .filter(|name| {
            Path::new(&paths::join(home, &[".claude", "skills", name, "SKILL.md"])).exists()
        })
        .cloned()
        .collect();
    if installed.is_empty() {
        return Err(LibraryError::user(
            "Không có skill nào trong ~/.claude/skills khớp tên đã chọn.",
        ));
    }
    let mut changed: Vec<String> = Vec::new();
    claude_settings::mutate(home, &mut |settings| {
        let current = settings.get("skillOverrides");
        if current.is_some_and(|value| !value.is_record()) {
            return Err(LibraryError::user(
                "Không thể cập nhật vì skillOverrides trong settings.json không hợp lệ.",
            ));
        }
        let mut overrides = current.cloned().unwrap_or(Json::Obj(Vec::new()));
        changed = installed
            .iter()
            .filter(|name| mode_for_skill(&overrides, name, None) == "on")
            .cloned()
            .collect();
        if changed.is_empty() {
            return Ok(false);
        }
        for name in &changed {
            overrides.set(name, Json::Str("name-only".to_owned()));
        }
        settings.set("skillOverrides", overrides);
        Ok(true)
    })?;
    Ok(changed)
}

/// The scan result the page reads, cached until a refresh (per host process, like Node's module state).
#[derive(Debug, Default)]
pub(crate) struct Skills {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    cached: Option<Vec<Value>>,
    paths: HashMap<String, String>,
    reason: Option<String>,
}

impl Skills {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `readSkills(refresh)`.
    pub(crate) async fn read(&self, home: &str, refresh: bool) -> Vec<Value> {
        if let Some(cached) = self.lock().cached.clone().filter(|_| !refresh) {
            return cached;
        }
        let home = home.to_owned();
        let scanned = tokio::task::spawn_blocking(move || scan(&home)).await;
        let Ok(scanned) = scanned else {
            return Vec::new();
        };
        let mut state = self.lock();
        state.reason = scanned.reason;
        state.cached = Some(scanned.skills.clone());
        state.paths = scanned.paths;
        scanned.skills
    }

    /// `skillsSourceReason()`.
    pub(crate) fn reason(&self) -> Option<String> {
        self.lock().reason.clone()
    }

    /// `previewSkill(id, sourceId)`.
    pub(crate) fn preview(
        &self,
        id: &str,
        source_id: Option<&str>,
    ) -> Result<Preview, LibraryError> {
        let paths = self.lock().paths.clone();
        preview(&paths, id, source_id)
    }

    /// Forgets the cached scan (the next read scans again).
    pub(crate) fn invalidate(&self) {
        self.lock().cached = None;
    }

    /// Forgets everything (a Node generation ended: a Node restart cleared it too).
    pub(crate) fn clear(&self) {
        *self.lock() = State::default();
    }
}
