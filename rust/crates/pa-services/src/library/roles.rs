//! The Claude roles page and its writes (port of `server/src/library/claudeRoles.ts`): built-in
//! roles with an optional override file, the user's `~/.claude/agents` roles and enabled plugins' roles.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{Value, json};

use super::claude_settings;
use super::error::LibraryError;
use super::jsre::{
    DOT, WS, locale_compare, number_to_string, re, split_lines, trim_js, truthy, unquote,
};
use super::ojson::Json;
use super::paths;

struct BuiltIn {
    name: &'static str,
    description: &'static str,
    override_description: &'static str,
    color: &'static str,
}

const BUILT_INS: [BuiltIn; 3] = [
    BuiltIn {
        name: "Explore",
        description: "Khám phá mã nguồn, chỉ đọc.",
        override_description: "Fast read-only agent for searching and understanding a codebase. Use to find files, search code, and answer questions about how code works without changing it.",
        color: "cyan",
    },
    BuiltIn {
        name: "Plan",
        description: "Lập kế hoạch, chỉ đọc.",
        override_description: "Read-only research agent used in plan mode. Use to gather codebase context before presenting a plan.",
        color: "blue",
    },
    BuiltIn {
        name: "general-purpose",
        description: "Thực hiện các tác vụ tổng quát, có thể sửa tệp.",
        override_description: "General-purpose agent for complex multi-step tasks that need both research and code changes. Use when a task does not fit a more specialized agent.",
        color: "green",
    },
];

const VALID_MODELS: [&str; 5] = ["opus", "sonnet", "haiku", "fable", "inherit"];
const VALID_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const WRITE_TOOLS: [&str; 3] = ["Write", "Edit", "MultiEdit"];
const OVERRIDE_MARKER: &str = "<!-- board-override: role có sẵn, Agent Board tạo; xoá file này = dùng lại bản gốc của Claude -->";

static FRONTMATTER: LazyLock<Regex> =
    LazyLock::new(|| re(r"^---(\r?\n)((?s:.*?))\r?\n---(?:\r?\n|$)"));
static FRONTMATTER_REPLACE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^---(\r?\n)((?s:.*?))\r?\n---(\r?\n|$)"));
static FIELD: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^([A-Za-z][A-Za-z0-9_-]*):(?:[{WS}]*({DOT}*))?$")));
static BULLET: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^[{WS}]+-[{WS}]*")));
static MODEL_LINE: LazyLock<Regex> = LazyLock::new(|| re(r"(?m)^model:[^\r\n]*(\r?\n|$)"));

/// The frontmatter of a role file: its fields (a later duplicate replaces an earlier one) and the body.
#[derive(Debug)]
pub(crate) struct Frontmatter {
    fields: Vec<(String, String)>,
    /// What follows the closing rule.
    pub(crate) body: String,
}

impl Frontmatter {
    /// The value of `key`.
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

/// `frontmatter(content)`.
pub(crate) fn frontmatter(content: &str) -> Option<Frontmatter> {
    let caps = FRONTMATTER.captures(content)?;
    let end = caps.get(0)?.end();
    let lines = split_lines(caps.get(2)?.as_str());
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if let Some(field) = FIELD.captures(lines[index]) {
            let first = field.get(2).map_or("", |m| m.as_str());
            let mut values = vec![first.to_owned()];
            let key = field[1].to_owned();
            if trim_js(first).is_empty() && (key == "tools" || key == "disallowedTools") {
                while lines
                    .get(index + 1)
                    .is_some_and(|next| BULLET.is_match(next))
                {
                    index += 1;
                    values.push(BULLET.replace(lines[index], "").into_owned());
                }
            }
            let value = unquote(trim_js(&values.join(","))).to_owned();
            match fields.iter_mut().find(|(name, _)| *name == key) {
                Some(slot) => slot.1 = value,
                None => fields.push((key, value)),
            }
        }
        index += 1;
    }
    Some(Frontmatter {
        fields,
        body: content[end..].to_owned(),
    })
}

/// `values(field)`: a comma list, with the brackets of a YAML flow list removed.
fn values(field: Option<&str>) -> Vec<String> {
    let Some(field) = field.filter(|text| !text.is_empty()) else {
        return Vec::new();
    };
    let trimmed = trim_js(field);
    let trimmed = trimmed.strip_prefix('[').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix(']').unwrap_or(trimmed);
    trimmed
        .split(',')
        .map(|value| unquote(trim_js(value)).to_owned())
        .filter(|value| !value.is_empty())
        .collect()
}

struct Role {
    id: String,
    name: String,
    source: &'static str,
    plugin: Option<String>,
    description: String,
    model: String,
    effort: Option<String>,
    writes_files: bool,
    editable: bool,
    enabled: bool,
    file_path: Option<String>,
}

impl Role {
    fn to_value(&self) -> Value {
        let mut role = json!({
            "id": self.id,
            "name": self.name,
            "source": self.source,
            "description": self.description,
            "model": self.model,
            "effort": self.effort,
            "writesFiles": self.writes_files,
            "editable": self.editable,
            "enabled": self.enabled,
            "overridden": false,
        });
        if let Some(plugin) = &self.plugin {
            role["plugin"] = json!(plugin);
        }
        if let Some(path) = &self.file_path {
            role["filePath"] = json!(path);
        }
        role
    }
}

fn role_from_content(
    content: &str,
    source: &'static str,
    file_path: &str,
    plugin: Option<&str>,
) -> Option<Role> {
    let parsed = frontmatter(content)?;
    let name = parsed
        .get("name")
        .map(trim_js)
        .filter(|text| !text.is_empty())?;
    let tools = values(parsed.get("tools"));
    let disallowed = values(parsed.get("disallowedTools"));
    let writes = |list: &[String]| list.iter().any(|tool| WRITE_TOOLS.contains(&tool.as_str()));
    let can_write = !writes(&disallowed) && (tools.is_empty() || writes(&tools));
    Some(Role {
        id: plugin.map_or_else(|| format!("user:{name}"), |p| format!("plugin:{p}:{name}")),
        name: plugin.map_or_else(|| name.to_owned(), |p| format!("{p}:{name}")),
        source,
        plugin: plugin.map(str::to_owned),
        description: parsed.get("description").unwrap_or("").to_owned(),
        model: parsed.get("model").unwrap_or("inherit").to_owned(),
        effort: parsed.get("effort").map(str::to_owned),
        writes_files: can_write,
        editable: source == "user",
        enabled: true,
        file_path: Some(file_path.to_owned()),
    })
}

fn read_record(path: &str) -> Json {
    fs::read(path)
        .ok()
        .and_then(|bytes| Json::parse(&String::from_utf8_lossy(&bytes)).ok())
        .filter(Json::is_record)
        .unwrap_or(Json::Obj(Vec::new()))
}

/// `enabledFromSettings`: whether `permissions.deny` lacks `Agent(name)`.
fn enabled_from_settings(settings: &Json, role_name: &str) -> bool {
    let entry = format!("Agent({role_name})");
    let denied = settings
        .get("permissions")
        .filter(|permissions| permissions.is_record())
        .and_then(|permissions| permissions.get("deny"))
        .and_then(Json::as_array)
        .is_some_and(|deny| {
            deny.iter()
                .any(|item| item.as_str() == Some(entry.as_str()))
        });
    !denied
}

fn version_parts(version: &str) -> Vec<Result<f64, String>> {
    version
        .split(['.', '-'])
        .map(|part| {
            if !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) {
                part.parse::<f64>().map_err(|_| part.to_owned())
            } else {
                Err(part.to_owned())
            }
        })
        .collect()
}

/// `latestVersion(left, right)` as an ordering.
pub(crate) fn latest_version_cmp(left: &str, right: &str) -> Ordering {
    let (a, b) = (version_parts(left), version_parts(right));
    for index in 0..a.len().max(b.len()) {
        let left_part = a.get(index).cloned().unwrap_or(Ok(0.0));
        let right_part = b.get(index).cloned().unwrap_or(Ok(0.0));
        if left_part == right_part {
            continue;
        }
        if let (Ok(x), Ok(y)) = (&left_part, &right_part) {
            return x.partial_cmp(y).unwrap_or(Ordering::Equal);
        }
        let text = |part: Result<f64, String>| match part {
            Ok(number) => number_to_string(number),
            Err(text) => text,
        };
        return locale_compare(&text(left_part), &text(right_part));
    }
    Ordering::Equal
}

/// `roleFiles(directory)`: the `.md` files of a folder.
fn role_files(directory: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.to_lowercase().ends_with(".md"))
        .map(|name| paths::join(directory, &[&name]))
        .collect()
}

fn read_text(path: &str) -> io::Result<String> {
    fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn plugin_versions(installed_plugins: &Json, plugin_key: &str, plugin_root: &str) -> Vec<String> {
    if let Some(entries) = installed_plugins.get(plugin_key).and_then(Json::as_array) {
        return entries
            .iter()
            .filter_map(|item| {
                if let Some(version) = item.get("version").and_then(Json::as_str) {
                    return Some(version.to_owned());
                }
                item.get("installPath")
                    .and_then(Json::as_str)
                    .map(paths::basename)
            })
            .collect();
    }
    fs::read_dir(plugin_root).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        },
    )
}

/// `scanClaudeRoles(home)`.
///
/// # Errors
/// A role file that exists but cannot be read.
pub(crate) fn try_scan(home: &str) -> Result<Vec<Value>, LibraryError> {
    let claude_dir = paths::join(home, &[".claude"]);
    let settings = read_record(&paths::join(&claude_dir, &["settings.json"]));
    let mut user_roles: Vec<Role> = Vec::new();
    for file in role_files(&paths::join(&claude_dir, &["agents"])) {
        if let Some(mut role) = role_from_content(&read_text(&file)?, "user", &file, None) {
            role.enabled = enabled_from_settings(&settings, &role.name);
            user_roles.push(role);
        }
    }
    let is_builtin = |name: &str| BUILT_INS.iter().any(|builtin| builtin.name == name);
    let mut roles: Vec<Value> = BUILT_INS
        .iter()
        .map(|builtin| {
            let overriding = user_roles.iter().rfind(|role| role.name == builtin.name);
            json!({
                "id": format!("builtin:{}", builtin.name),
                "name": builtin.name,
                "source": "builtin",
                "description": builtin.description,
                "model": overriding.map_or("inherit", |role| role.model.as_str()),
                "effort": overriding.and_then(|role| role.effort.clone()),
                "writesFiles": builtin.name == "general-purpose",
                "editable": true,
                "enabled": enabled_from_settings(&settings, builtin.name),
                "overridden": overriding.is_some(),
            })
        })
        .collect();
    roles.extend(
        user_roles
            .iter()
            .filter(|role| !is_builtin(&role.name))
            .map(Role::to_value),
    );

    let installed = read_record(&paths::join(
        &claude_dir,
        &["plugins", "installed_plugins.json"],
    ));
    let installed_plugins = installed
        .get("plugins")
        .filter(|value| value.is_record())
        .unwrap_or(&installed);
    let cache_root = paths::join(&claude_dir, &["plugins", "cache"]);
    let Some(enabled) = settings
        .get("enabledPlugins")
        .filter(|value| value.is_record())
    else {
        return Ok(roles);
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
        let mut versions = plugin_versions(installed_plugins, plugin_key, &plugin_root);
        versions.sort_by(|a, b| latest_version_cmp(a, b));
        let Some(version) = versions.last() else {
            continue;
        };
        for file in role_files(&paths::join(&plugin_root, &[version, "agents"])) {
            if let Some(mut role) =
                role_from_content(&read_text(&file)?, "plugin", &file, Some(plugin))
            {
                role.enabled = enabled_from_settings(&settings, &role.name);
                roles.push(role.to_value());
            }
        }
    }
    Ok(roles)
}

/// [`try_scan`] where an unreadable role file just leaves the roles empty.
#[cfg(test)]
pub(crate) fn scan_roles(home: &str) -> Vec<Value> {
    try_scan(home).unwrap_or_default()
}

/// `builtinOverrideContent`: the override file this board creates for a built-in role.
fn builtin_override_content(builtin: &BuiltIn) -> String {
    let mut lines = vec![
        "---".to_owned(),
        format!("name: {}", builtin.name),
        format!("description: {}", builtin.override_description),
    ];
    if builtin.name != "general-purpose" {
        lines.extend(
            [
                "tools: Read, Grep, Glob, Bash",
                "disallowedTools: Write, Edit",
                "omitClaudeMd: true",
            ]
            .map(str::to_owned),
        );
    }
    lines.extend([
        "model: inherit".to_owned(),
        format!("color: {}", builtin.color),
        "---".to_owned(),
        OVERRIDE_MARKER.to_owned(),
    ]);
    let body: [&str; 4] = match builtin.name {
        "Explore" => [
            "You are a fast, read-only agent for exploring and understanding a codebase.",
            "Search efficiently and inspect only files relevant to the question.",
            "Never create, edit, or delete files.",
            "Return a concise summary with file paths and line numbers; do not paste whole files.",
        ],
        "Plan" => [
            "You are a read-only research agent working in plan mode.",
            "Gather the codebase context needed to make a practical implementation plan.",
            "Never create, edit, or delete files.",
            "Return a concise summary with file paths and line numbers; do not paste whole files.",
        ],
        _ => [
            "You are a general-purpose agent for complex multi-step research and implementation.",
            "Complete the assigned work rather than stopping after analysis.",
            "Read relevant files before making focused changes.",
            "Report which files you changed and how you verified the result.",
        ],
    };
    lines.extend(body.map(str::to_owned));
    format!("{}\n", lines.join("\n"))
}

/// `replaceFrontmatterField`: sets (or with `None` removes) one frontmatter line.
///
/// # Errors
/// A user error when `content` has no frontmatter.
pub(crate) fn replace_frontmatter_field(
    content: &str,
    key: &str,
    value: Option<&str>,
) -> Result<String, LibraryError> {
    let caps = FRONTMATTER_REPLACE
        .captures(content)
        .ok_or_else(|| LibraryError::user("Không tìm thấy frontmatter của role."))?;
    let line_ending = caps.get(1).map_or("", |m| m.as_str());
    let closing = caps.get(3).map_or(0, |m| m.as_str().len());
    let whole_end = caps.get(0).map_or(0, |m| m.end()) - closing;
    let body_start = 3 + line_ending.len();
    let body_end = whole_end - 3;
    let body = &content[body_start..body_end];
    let field_line = re(&format!(r"(?m)^{}:[^\r\n]*(?:\r?\n|$)", regex::escape(key)));
    let join = |updated_body: &str| {
        format!(
            "{}{updated_body}{}",
            &content[..body_start],
            &content[body_end..]
        )
    };
    if let Some(found) = field_line.find(body) {
        let ending = if found.as_str().ends_with("\r\n") {
            "\r\n"
        } else if found.as_str().ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let replacement = value.map_or_else(String::new, |text| format!("{key}: {text}{ending}"));
        return Ok(join(&format!(
            "{}{replacement}{}",
            &body[..found.start()],
            &body[found.end()..]
        )));
    }
    let Some(text) = value else {
        return Ok(content.to_owned());
    };
    let insertion = format!("{key}: {text}{line_ending}");
    let offset = MODEL_LINE
        .find(body)
        .map_or(body.len(), |found| found.end());
    let separator = if offset == body.len() && !body.is_empty() && !body.ends_with('\n') {
        line_ending
    } else {
        ""
    };
    Ok(join(&format!(
        "{}{separator}{insertion}{}",
        &body[..offset],
        &body[offset..]
    )))
}

fn is_valid_model(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if VALID_MODELS.contains(&text) {
        return true;
    }
    let Some(rest) = text.strip_prefix("claude-") else {
        return false;
    };
    let mut chars = rest.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && rest.len() <= 61
        && rest
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

/// A role file that is not a `.md` role of Claude is never overwritten.
fn path_exists_error(path: &str, message: &str) -> Result<(), LibraryError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(LibraryError::user(message)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// `writeAtomically`.
fn write_atomically(path: &str, content: &str) -> Result<(), LibraryError> {
    fs::create_dir_all(paths::dirname(path))?;
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let temp = format!("{path}.{}.{millis}.tmp", std::process::id());
    let result = fs::write(&temp, content).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(Into::into)
}

struct Match {
    path: String,
    content: String,
    body: String,
}

fn apply_model_and_effort(mut content: String, request: &Value) -> Result<String, LibraryError> {
    if let Some(model) = request.get("model") {
        content = replace_frontmatter_field(&content, "model", model.as_str())?;
    }
    if let Some(effort) = request.get("effort") {
        content = replace_frontmatter_field(&content, "effort", effort.as_str())?;
    }
    Ok(content)
}

fn reset_role(
    agents_dir: &str,
    builtin: Option<&BuiltIn>,
    matches: &[Match],
) -> Result<(), LibraryError> {
    let builtin = builtin
        .ok_or_else(|| LibraryError::user("Chỉ có thể khôi phục role có sẵn của Claude."))?;
    let user_made = "Không thể xoá bản ghi đè do người dùng tạo.";
    match matches {
        [] => path_exists_error(
            &paths::join(agents_dir, &[&format!("{}.md", builtin.name)]),
            user_made,
        ),
        [only] => {
            let body = only
                .body
                .strip_prefix("\r\n")
                .or_else(|| only.body.strip_prefix('\n'))
                .unwrap_or(&only.body);
            if split_lines(body)[0] != OVERRIDE_MARKER {
                return Err(LibraryError::user(user_made));
            }
            fs::remove_file(&only.path).map_err(Into::into)
        }
        _ => Err(LibraryError::user(
            "Không thể khôi phục vì có nhiều tệp ghi đè role này.",
        )),
    }
}

fn edit_role_file(
    agents_dir: &str,
    name: &str,
    builtin: Option<&BuiltIn>,
    role_source: Option<&str>,
    matches: &[Match],
    request: &Value,
) -> Result<(), LibraryError> {
    let model = request.get("model");
    let effort = request.get("effort");
    if model.is_some_and(|value| !is_valid_model(value)) {
        return Err(LibraryError::user("Model không hợp lệ."));
    }
    if effort.is_some_and(|value| {
        !value.is_null()
            && !value
                .as_str()
                .is_some_and(|text| VALID_EFFORTS.contains(&text))
    }) {
        return Err(LibraryError::user("Effort không hợp lệ."));
    }
    if let Some(builtin) = builtin {
        if matches.len() > 1 {
            return Err(LibraryError::user(
                "Không thể sửa vì có nhiều tệp ghi đè role này.",
            ));
        }
        let base = matches
            .first()
            .map_or_else(|| builtin_override_content(builtin), |m| m.content.clone());
        let updated = apply_model_and_effort(base, request)?;
        let path = matches.first().map_or_else(
            || paths::join(agents_dir, &[&format!("{name}.md")]),
            |m| m.path.clone(),
        );
        if matches.is_empty() {
            path_exists_error(
                &path,
                "Không thể ghi đè vì tệp đã tồn tại nhưng không phải role Claude.",
            )?;
        }
        return write_atomically(&path, &updated);
    }
    let [only] = matches else {
        return Err(LibraryError::user(
            "Role này không sửa được model (role có sẵn hoặc của plugin).",
        ));
    };
    if role_source != Some("user") {
        return Err(LibraryError::user(
            "Role này không sửa được model (role có sẵn hoặc của plugin).",
        ));
    }
    write_atomically(
        &only.path,
        &apply_model_and_effort(only.content.clone(), request)?,
    )
}

fn set_enabled(home: &str, name: &str, enabled: bool) -> Result<(), LibraryError> {
    claude_settings::mutate(home, &mut |settings| {
        let current = settings.get("permissions");
        if current.is_some_and(|value| !value.is_record()) {
            return Err(LibraryError::user(
                "Không thể cập nhật quyền role vì mục permissions trong settings.json không hợp lệ.",
            ));
        }
        let mut permissions = current.cloned().unwrap_or(Json::Obj(Vec::new()));
        let deny_value = permissions.get("deny");
        if deny_value.is_some_and(|value| value.as_array().is_none()) {
            return Err(LibraryError::user(
                "Không thể cập nhật quyền role vì permissions.deny trong settings.json không hợp lệ.",
            ));
        }
        let deny: Vec<Json> = deny_value.and_then(Json::as_array).map_or_else(Vec::new, <[Json]>::to_vec);
        let entry = Json::Str(format!("Agent({name})"));
        let mut filtered: Vec<Json> = deny.iter().filter(|item| **item != entry).cloned().collect();
        if !enabled {
            filtered.push(entry);
        }
        if filtered == deny {
            return Ok(false);
        }
        permissions.set("deny", Json::Arr(filtered));
        settings.set("permissions", permissions);
        Ok(true)
    })
    .map(|_| ())
}

/// One role change at a time in this process (read the role files, edit, write): Node ran them one
/// after the other on its event loop. Taken before the settings lock, never after it.
static ROLE_WRITES: Mutex<()> = Mutex::new(());

/// `setClaudeRole(home, request)`.
///
/// # Errors
/// A user error for an unknown role, an invalid value or a file that is not the board's to change.
pub(crate) fn set_claude_role(home: &str, request: &Value) -> Result<(), LibraryError> {
    let _writing = ROLE_WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    let name_value = request.get("name").unwrap_or(&Value::Null);
    if !truthy(name_value) {
        return Err(LibraryError::user("Không tìm thấy role."));
    }
    let name = name_value
        .as_str()
        .ok_or_else(|| LibraryError::other("role name is not a string"))?;
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err(LibraryError::user("Không tìm thấy role."));
    }
    let agents_dir = paths::join(home, &[".claude", "agents"]);
    let mut matches: Vec<Match> = Vec::new();
    for path in role_files(&agents_dir) {
        let content = read_text(&path)?;
        if let Some(parsed) =
            frontmatter(&content).filter(|parsed| parsed.get("name") == Some(name))
        {
            matches.push(Match {
                path,
                content,
                body: parsed.body,
            });
        }
    }
    let builtin = BUILT_INS.iter().find(|candidate| candidate.name == name);
    let roles = try_scan(home)?;
    let role = roles.iter().find(|candidate| candidate["name"] == name);
    if builtin.is_none() && role.is_none() {
        return Err(LibraryError::user("Không tìm thấy role."));
    }
    if request.get("reset") == Some(&Value::Bool(true)) {
        return reset_role(&agents_dir, builtin, &matches);
    }
    if request.get("model").is_some() || request.get("effort").is_some() {
        let source = role.and_then(|found| found["source"].as_str());
        edit_role_file(&agents_dir, name, builtin, source, &matches, request)?;
    } else if builtin.is_none() && matches.len() > 1 {
        return Err(LibraryError::user("Không tìm thấy role."));
    }
    match request.get("enabled") {
        Some(enabled) => set_enabled(home, name, truthy(enabled)),
        None => Ok(()),
    }
}
