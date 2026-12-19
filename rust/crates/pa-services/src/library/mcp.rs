//! The MCP page: servers merged from omp, Claude (user, project and plugin files) and agy configs,
//! and the connection check through `claude mcp list` (port of `server/src/library/mcp.ts`). The
//! public model is deliberately narrow: no arguments, environment, headers or credentials.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};
use url::Url;

use super::error::LibraryError;
use super::exec;
use super::jsre::{DOT, WS, re, trim_js};
use super::ojson::Json;
use super::paths;

const MCP_CHECK_TIMEOUT: Duration = Duration::from_secs(60);
const MCP_CHECK_MAX_BUFFER: usize = 1024 * 1024;
const MCP_FILE_ERROR: &str = "Không đọc được tệp cấu hình MCP.";
const MCP_CHECK_ERROR: &str = "Không thể kiểm tra kết nối MCP bằng Claude.";

static SSE_URL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)/sse(?:[?#]|$)"));
static MCP_LIST_LINE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?i)^[{WS}]*({DOT}+?):[{WS}]*{DOT}*-[{WS}]*(√[{WS}]*Connected|✗{DOT}*|![{WS}]*Needs authentication{DOT}*)[{WS}]*$"
    ))
});

/// What Claude reports for a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    /// `√ Connected`.
    Connected,
    /// Failed, or needs authentication.
    Error,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Error => "error",
        }
    }
}

/// One server of one config file.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub(crate) name: String,
    pub(crate) tools: Vec<String>,
    pub(crate) transport: &'static str,
    pub(crate) command_name: Option<String>,
    pub(crate) endpoint: Option<String>,
}

/// `safeEndpoint`: `scheme://host/path` of an http(s) URL; no credentials, query or fragment.
pub(crate) fn safe_endpoint(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    let port = url
        .port()
        .map_or_else(String::new, |port| format!(":{port}"));
    Some(format!("{}://{host}{port}{}", url.scheme(), url.path()))
}

fn candidate(name: &str, value: &Json, tool: &str) -> Option<Candidate> {
    if !value.is_record() {
        return None;
    }
    let command = value
        .get("command")
        .and_then(Json::as_str)
        .filter(|text| !text.is_empty());
    let raw_url = value.get("url").and_then(Json::as_str);
    let endpoint = raw_url
        .and_then(safe_endpoint)
        .filter(|text| !text.is_empty());
    let kind = value
        .get("type")
        .and_then(Json::as_str)
        .map_or_else(String::new, str::to_lowercase);
    let transport = if command.is_some() {
        "stdio"
    } else if kind == "sse"
        || kind == "http-sse"
        || raw_url.is_some_and(|text| SSE_URL.is_match(text))
    {
        "sse"
    } else {
        "http"
    };
    if command.is_none() && endpoint.is_none() {
        return None;
    }
    Some(Candidate {
        name: name.to_owned(),
        tools: vec![tool.to_owned()],
        transport,
        command_name: command.map(|text| paths::posix_basename(&text.replace('\\', "/"))),
        endpoint,
    })
}

/// `parseMcpServers`: untrusted config to the narrow public model.
pub(crate) fn parse_mcp_servers(value: &Json, tool: &str) -> Vec<Candidate> {
    if !value.is_record() {
        return Vec::new();
    }
    let servers = value
        .get("mcpServers")
        .filter(|inner| inner.is_record())
        .unwrap_or(value);
    servers
        .entries()
        .into_iter()
        .filter_map(|(name, config)| candidate(name, config, tool))
        .collect()
}

/// `parseClaudeMcpList`: only the status marker and name; raw CLI output never leaves this module.
pub(crate) fn parse_claude_mcp_list(output: &str) -> Vec<(String, Status)> {
    let mut statuses: Vec<(String, Status)> = Vec::new();
    for line in super::jsre::split_lines(output) {
        let Some(caps) = MCP_LIST_LINE.captures(line) else {
            continue;
        };
        let name = trim_js(&caps[1]).to_owned();
        let status = if caps[2].starts_with('√') {
            Status::Connected
        } else {
            Status::Error
        };
        match statuses.iter_mut().find(|(known, _)| *known == name) {
            Some(slot) => slot.1 = status,
            None => statuses.push((name, status)),
        }
    }
    statuses
}

/// `mergeMcpCandidates`: one entry per name, tools joined, the first transport and command kept.
pub(crate) fn merge_candidates(
    candidates: &[Candidate],
    statuses: &HashMap<String, String>,
) -> Vec<Value> {
    let mut merged: Vec<(String, Candidate)> = Vec::new();
    for item in candidates {
        match merged.iter_mut().find(|(name, _)| *name == item.name) {
            Some((_, prior)) => {
                for tool in &item.tools {
                    if !prior.tools.contains(tool) {
                        prior.tools.push(tool.clone());
                    }
                }
                if prior.command_name.is_none() {
                    prior.command_name.clone_from(&item.command_name);
                }
                if prior.endpoint.is_none() {
                    prior.endpoint.clone_from(&item.endpoint);
                }
            }
            None => merged.push((item.name.clone(), item.clone())),
        }
    }
    merged
        .into_iter()
        .map(|(name, item)| {
            let mut server = json!({
                "name": name,
                "tools": item.tools,
                "transport": item.transport,
                "status": statuses.get(&name).map_or("unchecked", String::as_str),
            });
            if let Some(command) = item.command_name {
                server["commandName"] = json!(command);
            }
            if let Some(endpoint) = item.endpoint {
                server["endpoint"] = json!(endpoint);
            }
            server
        })
        .collect()
}

/// What one read of the config files found.
#[derive(Debug, Default)]
pub(crate) struct Read {
    /// The merged servers of the page.
    pub(crate) servers: Vec<Value>,
    /// The files that could not be read (labels), in order.
    pub(crate) bad_sources: Vec<String>,
    /// Log lines for the board's log.
    pub(crate) warnings: Vec<String>,
}

fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

fn add_file_source(
    file: &str,
    tool: &str,
    label: &str,
    candidates: &mut Vec<Candidate>,
    read: &mut Read,
) {
    let parsed = match fs::read(file) {
        Ok(bytes) => Json::parse(&String::from_utf8_lossy(&bytes)).map_err(|_| ()),
        Err(error) if is_missing(&error) => return,
        Err(_) => Err(()),
    };
    match parsed {
        Ok(json) => candidates.extend(parse_mcp_servers(&json, tool)),
        Err(()) => source_failed(label, read),
    }
}

fn source_failed(label: &str, read: &mut Read) {
    if !read.bad_sources.iter().any(|known| known == label) {
        read.bad_sources.push(label.to_owned());
    }
    read.warnings.push(format!("{MCP_FILE_ERROR} ({label})"));
}

/// `enabledClaudePluginConfigs`: the `.mcp.json` of every version of every enabled plugin.
fn plugin_configs(home: &str) -> Vec<String> {
    let settings_file = paths::join(home, &[".claude", "settings.json"]);
    let Some(settings) = fs::read(settings_file)
        .ok()
        .and_then(|bytes| Json::parse(&String::from_utf8_lossy(&bytes)).ok())
    else {
        return Vec::new();
    };
    let Some(enabled) = settings
        .get("enabledPlugins")
        .filter(|value| value.is_record())
    else {
        return Vec::new();
    };
    let cache = paths::join(home, &[".claude", "plugins", "cache"]);
    let Ok(listing) = fs::read_dir(&cache) else {
        return Vec::new();
    };
    let marketplaces: Vec<String> = listing
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let mut configs = Vec::new();
    for (plugin_id, value) in enabled.entries() {
        if *value != Json::Bool(true) {
            continue;
        }
        let plugin_name = plugin_id.split('@').next().unwrap_or("");
        for marketplace in &marketplaces {
            let plugin_root = paths::join(&cache, &[marketplace, plugin_name]);
            let Ok(versions) = fs::read_dir(&plugin_root) else {
                continue;
            };
            for version in versions.flatten() {
                let name = version.file_name().to_string_lossy().into_owned();
                configs.push(paths::join(&plugin_root, &[&name, ".mcp.json"]));
            }
        }
    }
    configs
}

/// `readMcpServers(home)`.
pub(crate) fn read_servers(home: &str, statuses: &HashMap<String, String>) -> Read {
    let mut read = Read::default();
    let mut candidates = Vec::new();
    add_file_source(
        &paths::join(home, &[".omp", "agent", "mcp.json"]),
        "omp",
        "~/.omp/agent/mcp.json",
        &mut candidates,
        &mut read,
    );
    read_claude_json(home, &mut candidates, &mut read);
    for file in plugin_configs(home) {
        add_file_source(
            &file,
            "claude",
            "Claude plugin .mcp.json",
            &mut candidates,
            &mut read,
        );
    }
    add_file_source(
        &paths::join(home, &[".gemini", "config", "mcp_config.json"]),
        "agy",
        "~/.gemini/config/mcp_config.json",
        &mut candidates,
        &mut read,
    );
    read.servers = merge_candidates(&candidates, statuses);
    read
}

fn read_claude_json(home: &str, candidates: &mut Vec<Candidate>, read: &mut Read) {
    let file = paths::join(home, &[".claude.json"]);
    let claude = match fs::read(&file) {
        Ok(bytes) => Json::parse(&String::from_utf8_lossy(&bytes))
            .ok()
            .filter(Json::is_record),
        Err(error) if is_missing(&error) => return,
        Err(_) => None,
    };
    let Some(claude) = claude else {
        source_failed("~/.claude.json", read);
        return;
    };
    candidates.extend(parse_mcp_servers(
        claude.get("mcpServers").unwrap_or(&Json::Null),
        "claude",
    ));
    let Some(projects) = claude.get("projects").filter(|value| value.is_record()) else {
        return;
    };
    for (project_path, project) in projects.entries() {
        if !project.is_record() {
            continue;
        }
        let basename = paths::basename(project_path);
        let short_name = if basename.is_empty() {
            project_path
        } else {
            &basename
        };
        for mut item in
            parse_mcp_servers(project.get("mcpServers").unwrap_or(&Json::Null), "claude")
        {
            item.name = format!("{} ({short_name})", item.name);
            candidates.push(item);
        }
    }
}

/// `mcpSourceReason` for the labels of the files that could not be read.
pub(crate) fn source_reason(bad_sources: &[String]) -> Option<String> {
    (!bad_sources.is_empty()).then(|| {
        format!(
            "Đã bỏ qua cấu hình MCP không hợp lệ: {}.",
            bad_sources.join(", ")
        )
    })
}

/// The status each server last got from a check (per host process, like Node's module state), and
/// the files the latest read could not use.
#[derive(Debug, Default)]
pub(crate) struct Mcp {
    statuses: Mutex<HashMap<String, String>>,
    bad_sources: Mutex<Vec<String>>,
}

impl Mcp {
    fn statuses(&self) -> HashMap<String, String> {
        self.statuses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_status(&self, name: &str, status: &str) {
        self.statuses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_owned(), status.to_owned());
    }

    /// `readMcpServers(refresh)`: also notes which files could not be read.
    pub(crate) async fn read(&self, home: &str) -> Read {
        let home = home.to_owned();
        let statuses = self.statuses();
        let read = tokio::task::spawn_blocking(move || read_servers(&home, &statuses))
            .await
            .unwrap_or_default();
        self.bad_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone_from(&read.bad_sources);
        read
    }

    /// `mcpSourceReason()` after the latest read.
    pub(crate) fn reason(&self) -> Option<String> {
        source_reason(
            &self
                .bad_sources
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Forgets the statuses and reasons (a Node generation ended: a Node restart cleared them too).
    pub(crate) fn clear(&self) {
        self.statuses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.bad_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// `checkMcpConnection(name)`: asks `claude mcp list` and records the status of the Claude servers.
    pub(crate) async fn check(&self, home: &str, name: &str) -> Result<Vec<String>, LibraryError> {
        let read = self.read(home).await;
        let servers = &read.servers;
        if !servers.iter().any(|server| server["name"] == name) {
            return Err(LibraryError::user(
                "Không tìm thấy máy chủ MCP cần kiểm tra.",
            ));
        }
        let claude_servers: Vec<&str> = servers
            .iter()
            .filter(|server| {
                server["tools"]
                    .as_array()
                    .is_some_and(|tools| tools.iter().any(|tool| tool == "claude"))
            })
            .filter_map(|server| server["name"].as_str())
            .collect();
        let run = exec::run(
            "claude",
            &["mcp", "list"],
            MCP_CHECK_TIMEOUT,
            MCP_CHECK_MAX_BUFFER,
        )
        .await;
        let output = match run {
            Ok(output) if output.code == 0 => output,
            _ => {
                for server in &claude_servers {
                    self.set_status(server, "error");
                }
                return Err(LibraryError::user(MCP_CHECK_ERROR));
            }
        };
        let statuses = parse_claude_mcp_list(&output.stdout);
        for server in &claude_servers {
            let status = statuses
                .iter()
                .find(|(known, _)| known == server)
                .map(|(_, status)| status.as_str());
            self.set_status(server, status.unwrap_or("unchecked"));
        }
        if !claude_servers.contains(&name) {
            self.set_status(name, "unchecked");
        }
        Ok(read.warnings)
    }
}
