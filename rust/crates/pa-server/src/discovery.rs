//! Discovery files of a standalone board: the persisted token
//! (`~/.pixel-agents/standalone-token`, `serverToken.ts`), the legacy pointer
//! `server.json` and the registry entry `servers/<pid>-<port>.json`
//! (`server.ts`), written tmp + rename with mode 0600 in a 0700 directory, as
//! Node writes them.
//!
//! Scope: one board process; every function takes the home directory, so tests
//! never touch the operator's `~/.pixel-agents`. Temporary names carry this
//! process's pid and `rust` (Node uses fixed `.tmp` names), so a Node and a
//! Rust board starting together never write each other's temp file.

use std::fmt::{self, Write as _};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth;

/// Directory under the home holding the discovery files.
pub const SERVER_JSON_DIR: &str = ".pixel-agents";
/// The legacy single-server pointer.
pub const SERVER_JSON_NAME: &str = "server.json";
/// Registry directory (one entry per live server).
pub const SERVERS_DIR: &str = "servers";
/// The persisted standalone token.
pub const STANDALONE_TOKEN_FILE_NAME: &str = "standalone-token";
/// Registry record format version.
pub const SERVER_REGISTRY_PROTOCOL_VERSION: u32 = 1;

/// What a standalone server exposes, as the operator asked at launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandaloneAccess {
    /// Whether the browser may launch agents and attach to their terminals.
    pub terminal: bool,
    /// Bind address.
    pub host: String,
    /// Normalized, sorted `--allowed-host` names.
    pub allowed_hosts: Vec<String>,
}

/// One discovery record, in Node's field order.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    /// Listening port.
    pub port: u16,
    /// Board process id.
    pub pid: u32,
    /// The board token. Never logged ([`fmt::Debug`] redacts it).
    pub token: String,
    /// Start time, ms since the epoch.
    pub started_at: u64,
    /// Whether this server serves the SPA (standalone).
    pub serves_spa: bool,
    /// Registry record format version.
    pub protocol: u32,
    /// Standalone access; absent on embedded servers.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub standalone: Option<StandaloneAccess>,
}

impl fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerConfig")
            .field("port", &self.port)
            .field("pid", &self.pid)
            .field("token", &"[redacted]")
            .field("started_at", &self.started_at)
            .field("serves_spa", &self.serves_spa)
            .field("protocol", &self.protocol)
            .field("standalone", &self.standalone)
            .finish()
    }
}

const USABLE_TOKEN_MIN: usize = 16;
const USABLE_TOKEN_MAX: usize = 128;
const MIN_PORT: f64 = 1.0;
const MAX_PORT: f64 = 65_535.0;
/// `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// A fresh UUID v4 from the OS CSPRNG (`crypto.randomUUID`).
///
/// # Errors
///
/// The OS random source failed.
pub fn random_uuid() -> io::Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = bytes.iter().fold(String::with_capacity(32), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn usable_token(token: &str) -> bool {
    (USABLE_TOKEN_MIN..=USABLE_TOKEN_MAX).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The persisted standalone token (`loadOrCreateStandaloneToken`): the file's
/// token when usable, else a fresh UUID written tmp + rename, mode 0600.
/// `rotate` always mints.
///
/// # Errors
///
/// Only a rotation that did not land (the leaked token would come back on the
/// next start). Any other write failure warns and returns a per-process token.
pub fn load_or_create_token(home: &Path, rotate: bool) -> Result<String, String> {
    let dir = home.join(SERVER_JSON_DIR);
    let file = dir.join(STANDALONE_TOKEN_FILE_NAME);
    if !rotate && let Ok(existing) = fs::read_to_string(&file) {
        let existing = existing.trim();
        if usable_token(existing) {
            return Ok(existing.to_owned());
        }
    }
    let token = random_uuid().map_err(|e| format!("Could not mint the server token: {e}"))?;
    match persist(&dir, &file, format!("{token}\n").as_bytes()) {
        Ok(()) => Ok(token),
        Err(error) if rotate => Err(format!("Could not rotate the server token: {error}")),
        Err(error) => {
            eprintln!(
                "[Pixel Agents] Could not persist the server token ({error}); using a per-process token."
            );
            Ok(token)
        }
    }
}

/// Writes `bytes` to `file` through a temp file and a rename, creating
/// `dir` with mode 0700 first; the file is created with mode 0600.
fn persist(dir: &Path, file: &Path, bytes: &[u8]) -> io::Result<()> {
    if !dir.is_dir() {
        create_private_dir(dir)?;
    }
    let mut tmp_name = file.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.rust.tmp", std::process::id()));
    let tmp = file.with_file_name(tmp_name);
    let _ = fs::remove_file(&tmp);
    let written = write_private(&tmp, bytes).and_then(|()| fs::rename(&tmp, file));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn safe_integer(value: Option<&Value>) -> Option<f64> {
    let number = value?.as_f64()?;
    (number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER).then_some(number)
}

/// `isServerTarget`: the contact fields of current and legacy records.
fn is_server_target(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let port_ok =
        safe_integer(record.get("port")).is_some_and(|p| (MIN_PORT..=MAX_PORT).contains(&p));
    let pid_ok = safe_integer(record.get("pid")).is_some_and(|p| p > 0.0);
    let token_ok = record
        .get("token")
        .and_then(Value::as_str)
        .is_some_and(|t| !t.is_empty());
    let log_ok = record.get("debugLog").is_none_or(Value::is_string);
    port_ok && pid_ok && token_ok && log_ok
}

fn is_standalone_access(value: &Value) -> bool {
    value.get("terminal").is_some_and(Value::is_boolean)
        && value.get("host").is_some_and(Value::is_string)
        && value
            .get("allowedHosts")
            .and_then(Value::as_array)
            .is_some_and(|hosts| hosts.iter().all(Value::is_string))
}

/// `isServerConfig`: a complete current-version registry record.
#[must_use]
pub fn is_server_config(value: &Value) -> bool {
    if !is_server_target(value) {
        return false;
    }
    safe_integer(value.get("startedAt")).is_some_and(|t| t >= 0.0)
        && value.get("servesSpa").is_some_and(Value::is_boolean)
        && value.get("protocol").and_then(Value::as_u64)
            == Some(u64::from(SERVER_REGISTRY_PROTOCOL_VERSION))
        && value.get("standalone").is_none_or(is_standalone_access)
}

/// Every live registry entry; dead, malformed and unreadable `*.json` entries
/// are deleted (`readAndPruneRegistry`).
#[must_use]
pub fn read_and_prune_registry(home: &Path, alive: &dyn Fn(u32) -> bool) -> Vec<ServerConfig> {
    let dir = home.join(SERVER_JSON_DIR).join(SERVERS_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut live = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let parsed = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(is_server_config)
            .and_then(|value| serde_json::from_value::<ServerConfig>(value).ok());
        match parsed {
            Some(config) if alive(config.pid) => live.push(config),
            _ => {
                let _ = fs::remove_file(&path);
            }
        }
    }
    live
}

fn registry_entry(home: &Path, config: &ServerConfig) -> PathBuf {
    home.join(SERVER_JSON_DIR)
        .join(SERVERS_DIR)
        .join(format!("{}-{}.json", config.pid, config.port))
}

/// Writes `server.json` and this server's registry entry (dual-write, as
/// Node). Returns one message per file that could not be written.
#[must_use]
pub fn write_discovery(home: &Path, config: &ServerConfig) -> Vec<String> {
    let mut failures = Vec::new();
    let text = match serde_json::to_string_pretty(config) {
        Ok(text) => text,
        Err(error) => return vec![format!("Failed to write server.json: {error}")],
    };
    let dir = home.join(SERVER_JSON_DIR);
    if let Err(error) = persist(&dir, &dir.join(SERVER_JSON_NAME), text.as_bytes()) {
        failures.push(format!("Failed to write server.json: {error}"));
    }
    if let Err(error) = persist(
        &dir.join(SERVERS_DIR),
        &registry_entry(home, config),
        text.as_bytes(),
    ) {
        failures.push(format!("Failed to write registry entry: {error}"));
    }
    failures
}

/// Removes this server's registry entry, and `server.json` only while it
/// still names this server's pid (another server may own the pointer now).
pub fn remove_discovery(home: &Path, config: &ServerConfig) {
    let pointer = home.join(SERVER_JSON_DIR).join(SERVER_JSON_NAME);
    let ours = fs::read_to_string(&pointer)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|value| {
            is_server_target(&value)
                && value.get("pid").and_then(Value::as_u64) == Some(u64::from(config.pid))
        });
    if ours {
        let _ = fs::remove_file(&pointer);
    }
    let _ = fs::remove_file(registry_entry(home, config));
}

/// `--allowed-host` names as recorded: normalized, de-duplicated, sorted.
#[must_use]
pub fn normalized_allowed_hosts(hosts: &[String]) -> Vec<String> {
    let mut names: Vec<String> = hosts
        .iter()
        .filter_map(|host| auth::normalize_hostname(Some(host)))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pa-server-disc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("temp home: {e}"));
        dir
    }

    fn token_file(home: &Path) -> PathBuf {
        home.join(SERVER_JSON_DIR).join(STANDALONE_TOKEN_FILE_NAME)
    }

    fn config(pid: u32, port: u16) -> ServerConfig {
        ServerConfig {
            port,
            pid,
            token: "tok-0123456789abcdef".to_owned(),
            started_at: 1_700_000_000_000,
            serves_spa: true,
            protocol: SERVER_REGISTRY_PROTOCOL_VERSION,
            standalone: Some(StandaloneAccess {
                terminal: true,
                host: "127.0.0.1".to_owned(),
                allowed_hosts: vec![],
            }),
        }
    }

    #[test]
    fn a_token_is_minted_persisted_and_reused() {
        let home = temp_home("mint");
        let token = load_or_create_token(&home, false).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(token.len(), 36);
        assert_eq!(token.as_bytes()[14], b'4', "UUID v4");
        let stored = fs::read_to_string(token_file(&home)).unwrap_or_default();
        assert_eq!(
            stored,
            format!("{token}\n"),
            "token file holds the token and a newline"
        );
        let again = load_or_create_token(&home, false).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(again, token, "the persisted token is reused");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(token_file(&home)).map(|m| m.permissions().mode() & 0o777);
            assert_eq!(mode.ok(), Some(0o600));
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_damaged_token_is_replaced_and_a_usable_one_is_trimmed() {
        let home = temp_home("damaged");
        fs::create_dir_all(home.join(SERVER_JSON_DIR)).unwrap_or_default();
        fs::write(token_file(&home), "short").unwrap_or_default();
        let minted = load_or_create_token(&home, false).unwrap_or_else(|e| panic!("{e}"));
        assert_ne!(minted, "short");
        fs::write(token_file(&home), "  Abc-0123456789abcdef \n").unwrap_or_default();
        let kept = load_or_create_token(&home, false).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(kept, "Abc-0123456789abcdef");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn rotate_replaces_the_token_and_fails_loudly_when_it_cannot() {
        let home = temp_home("rotate");
        let first = load_or_create_token(&home, false).unwrap_or_else(|e| panic!("{e}"));
        let rotated = load_or_create_token(&home, true).unwrap_or_else(|e| panic!("{e}"));
        assert_ne!(rotated, first);
        let stored = fs::read_to_string(token_file(&home)).unwrap_or_default();
        assert_eq!(stored, format!("{rotated}\n"));
        // A HOME that is a file: the directory cannot be made.
        let blocked = home.join("blocked");
        fs::write(&blocked, "x").unwrap_or_default();
        let error = load_or_create_token(&blocked, true)
            .err()
            .unwrap_or_default();
        assert!(
            error.starts_with("Could not rotate the server token:"),
            "{error}"
        );
        let fallback = load_or_create_token(&blocked, false).unwrap_or_default();
        assert_eq!(
            fallback.len(),
            36,
            "a per-process token when the file cannot be written"
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn discovery_files_carry_exactly_the_node_fields() {
        let home = temp_home("write");
        let cfg = config(std::process::id(), 41_234);
        assert_eq!(write_discovery(&home, &cfg).len(), 0);
        let dir = home.join(SERVER_JSON_DIR);
        let server_json = fs::read_to_string(dir.join(SERVER_JSON_NAME)).unwrap_or_default();
        let parsed: Value = serde_json::from_str(&server_json).unwrap_or_default();
        let mut keys: Vec<&str> = parsed
            .as_object()
            .map_or_else(Vec::new, |o| o.keys().map(String::as_str).collect());
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "pid",
                "port",
                "protocol",
                "servesSpa",
                "standalone",
                "startedAt",
                "token"
            ]
        );
        assert_eq!(
            parsed["standalone"],
            json!({ "terminal": true, "host": "127.0.0.1", "allowedHosts": [] })
        );
        assert!(
            server_json.starts_with("{\n  \"port\": 41234,"),
            "pretty-printed like JSON.stringify(_, null, 2)"
        );
        let entry = dir
            .join(SERVERS_DIR)
            .join(format!("{}-41234.json", std::process::id()));
        assert_eq!(fs::read_to_string(&entry).unwrap_or_default(), server_json);
        assert!(is_server_config(&parsed));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [dir.join(SERVER_JSON_NAME), entry.clone()] {
                let mode = fs::metadata(&file).map(|m| m.permissions().mode() & 0o777);
                assert_eq!(mode.ok(), Some(0o600));
            }
        }
        remove_discovery(&home, &cfg);
        assert!(!dir.join(SERVER_JSON_NAME).exists());
        assert!(!entry.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn stop_keeps_another_servers_pointer() {
        let home = temp_home("other");
        let ours = config(std::process::id(), 41_235);
        let theirs = config(std::process::id().wrapping_add(1), 41_236);
        assert_eq!(write_discovery(&home, &ours).len(), 0);
        assert_eq!(write_discovery(&home, &theirs).len(), 0);
        remove_discovery(&home, &ours);
        assert!(
            home.join(SERVER_JSON_DIR).join(SERVER_JSON_NAME).exists(),
            "another pid owns server.json"
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn pruning_drops_dead_and_malformed_entries() {
        let home = temp_home("prune");
        let live = config(100, 41_237);
        let dead = config(200, 41_238);
        assert_eq!(write_discovery(&home, &live).len(), 0);
        assert_eq!(write_discovery(&home, &dead).len(), 0);
        let servers = home.join(SERVER_JSON_DIR).join(SERVERS_DIR);
        fs::write(servers.join("broken.json"), "{").unwrap_or_default();
        fs::write(
            servers.join("old.json"),
            r#"{"port":1,"pid":5,"token":"t"}"#,
        )
        .unwrap_or_default();
        fs::write(servers.join("notes.txt"), "kept").unwrap_or_default();
        let found = read_and_prune_registry(&home, &|pid| pid == 100);
        assert_eq!(found.iter().map(|c| c.pid).collect::<Vec<_>>(), [100]);
        assert!(!servers.join("200-41238.json").exists());
        assert!(!servers.join("broken.json").exists());
        assert!(!servers.join("old.json").exists());
        assert!(servers.join("notes.txt").exists());
        assert_eq!(
            read_and_prune_registry(&home.join("missing"), &|_| true).len(),
            0
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn server_config_validation_follows_node() {
        let good = json!({"port": 3197, "pid": 4, "token": "t", "startedAt": 0, "servesSpa": true, "protocol": 1});
        assert!(is_server_config(&good));
        for (key, bad) in [
            ("port", json!(0)),
            ("port", json!(65_536)),
            ("port", json!(3.5)),
            ("pid", json!(0)),
            ("token", json!("")),
            ("startedAt", json!(-1)),
            ("servesSpa", json!("yes")),
            ("protocol", json!(2)),
            ("debugLog", json!(1)),
            ("standalone", json!({"terminal": true, "host": "h"})),
        ] {
            let mut value = good.clone();
            value[key] = bad;
            assert!(!is_server_config(&value), "{key} must be refused");
        }
        let mut with_log = good.clone();
        with_log["debugLog"] = json!("C:/log.txt");
        assert!(is_server_config(&with_log));
        assert!(!is_server_config(&json!([1])));
    }

    #[test]
    fn allowed_hosts_are_normalized_deduplicated_and_sorted() {
        let hosts: Vec<String> = ["B.example", "a.example", "b.example:80", "[::1]"]
            .iter()
            .map(|h| (*h).to_owned())
            .collect();
        assert_eq!(
            normalized_allowed_hosts(&hosts),
            ["::1", "a.example", "b.example"]
        );
    }

    #[test]
    fn debug_output_never_shows_the_token() {
        let shown = format!("{:?}", config(1, 2));
        assert!(!shown.contains("tok-0123456789abcdef"));
    }
}
