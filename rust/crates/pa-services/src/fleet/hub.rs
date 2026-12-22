//! The fleet hub client (`config.ts`, `hubClient.ts`, `commandQueue.ts`): reads
//! ~/.pixel-agents/fleet.json, signs a short-lived `EdDSA` token with the board's key and
//! reads `/v1/fleet` and `/v1/commands` over HTTPS. The private keys never leave this process.

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;

use super::consts::{CACHE, COMMAND_ISSUER, FETCH_TIMEOUT};
use super::error::FleetError;
use crate::library::jsre::trim_js;

/// `base64url('{"alg":"EdDSA","typ":"JWT"}')`.
const JWT_HEADER: &str = "eyJhbGciOiJFZERTQSIsInR5cCI6IkpXVCJ9";
/// PKCS#8 v1 prefix of an Ed25519 private key; the 32-byte seed follows (what Node exports).
const PKCS8_ED25519_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];
/// SPKI prefix of an Ed25519 public key; the 32-byte key follows.
const SPKI_ED25519_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// The user's home as Node's `os.homedir()` reads it.
pub(crate) fn home_dir() -> PathBuf {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name).map_or_else(PathBuf::new, PathBuf::from)
}

/// `path.resolve` without touching the disk: `..` and `.` are folded.
pub(crate) fn resolve(base: &Path, path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in base.join(path).components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// `FleetConfig`: the hub (https only, no trailing slash) and the read key's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FleetConfig {
    pub(crate) hub: url::Url,
    pub(crate) key_path: PathBuf,
}

pub(crate) fn config_path(home: &Path) -> PathBuf {
    home.join(".pixel-agents").join("fleet.json")
}

/// `readFleetConfig`: a missing or malformed file reads as no fleet.
pub(crate) async fn read_config(file: &Path) -> Option<FleetConfig> {
    let text = tokio::fs::read_to_string(file).await.ok()?;
    let parsed: Value = serde_json::from_str(&text).ok()?;
    let object = parsed.as_object()?;
    let hub = trim_js(object.get("hub")?.as_str()?);
    let key = trim_js(object.get("keyPath")?.as_str()?);
    if hub.is_empty() || key.is_empty() {
        return None;
    }
    let hub = url::Url::parse(hub).ok()?;
    if hub.scheme() != "https" {
        return None;
    }
    let dir = file.parent().unwrap_or_else(|| Path::new(""));
    Some(FleetConfig {
        hub,
        key_path: resolve(dir, Path::new(key)),
    })
}

fn pem_body(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();
    STANDARD.decode(body).ok()
}

fn key_pair(pem: &str) -> Result<Ed25519KeyPair, FleetError> {
    let der = pem_body(pem).ok_or_else(|| FleetError::Other("invalid private key".to_owned()))?;
    Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der)
        .map_err(|_| FleetError::Other("unsupported private key".to_owned()))
}

/// A random v4 UUID, as `randomUUID()` writes it.
pub(crate) fn random_uuid() -> String {
    let mut bytes = [0_u8; 16];
    let _ = SystemRandom::new().fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    });
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// `signHubToken`: a five-minute token for one hub role.
pub(crate) fn sign_token(
    pem: &str,
    now_ms: u64,
    issuer: &str,
    role: &str,
) -> Result<String, FleetError> {
    let pair = key_pair(pem)?;
    let iat = now_ms / 1000;
    let payload = format!(
        r#"{{"iss":{},"aud":"fleet-hub","role":{},"iat":{iat},"exp":{},"jti":"{}"}}"#,
        Value::from(issuer),
        Value::from(role),
        iat + 300,
        random_uuid()
    );
    let signing = format!("{JWT_HEADER}.{}", URL_SAFE_NO_PAD.encode(payload));
    let signature = URL_SAFE_NO_PAD.encode(pair.sign(signing.as_bytes()).as_ref());
    Ok(format!("{signing}.{signature}"))
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = STANDARD.encode(der);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect();
    format!(
        "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
        lines.join("\n")
    )
}

/// The SPKI PEM of a private key's public half, as Node exports it.
pub(crate) fn public_key_pem(private_pem: &str) -> Result<String, FleetError> {
    let pair = key_pair(private_pem)?;
    let mut der = SPKI_ED25519_PREFIX.to_vec();
    der.extend_from_slice(pair.public_key().as_ref());
    Ok(pem("PUBLIC KEY", &der))
}

/// A new Ed25519 private key as PKCS#8 v1 PEM (the form Node's `generateKeyPairSync` exports).
fn new_private_key_pem() -> Result<String, FleetError> {
    let mut seed = [0_u8; 32];
    SystemRandom::new()
        .fill(&mut seed)
        .map_err(|_| FleetError::Other("no randomness".to_owned()))?;
    let mut der = PKCS8_ED25519_PREFIX.to_vec();
    der.extend_from_slice(&seed);
    Ok(pem("PRIVATE KEY", &der))
}

/// Same-file writers of this process take turns (the command key is created at most once).
static KEY_LOCK: Mutex<()> = Mutex::new(());

/// `ensureCommandKey`: the board's command key, created once, owner-only and never replaced.
/// `created` tells the caller the hub cannot know it yet.
pub(crate) fn ensure_command_key(file: &Path) -> Result<(String, bool), FleetError> {
    ensure_command_key_with(file, |from, to| std::fs::hard_link(from, to))
}

/// `ensure_command_key` with the link step given (a test stands in for a volume without links).
pub(crate) fn ensure_command_key_with(
    file: &Path,
    link: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<(String, bool), FleetError> {
    let _turn = KEY_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if let Ok(pem) = std::fs::read_to_string(file) {
        return Ok((pem, false));
    }
    let pem = new_private_key_pem()?;
    let read_theirs = || {
        std::fs::read_to_string(file)
            .map(|pem| (pem, false))
            .map_err(|error| FleetError::Other(error.to_string()))
    };
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|error| FleetError::Other(error.to_string()))?;
    }
    // Written whole under a Rust-only name, then linked in place: a link never replaces an
    // existing key (Node's `wx`), and no reader ever sees half a key.
    let tmp = file.with_extension(format!(
        "pem.rust-{}-{}.tmp",
        std::process::id(),
        random_uuid()
    ));
    if write_owner_only(&tmp, &pem).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return read_theirs();
    }
    let linked = link(&tmp, file);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok((pem, true)),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => read_theirs(),
        // No links on this volume (FAT, exFAT, some shares): written in place with `create_new`,
        // Node's `wx`, which still never replaces a key another writer made first.
        Err(_) => match write_owner_only(file, &pem) {
            Ok(()) => Ok((pem, true)),
            Err(_) => read_theirs(),
        },
    }
}

fn write_owner_only(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut handle = options.open(file)?;
    handle.write_all(text.as_bytes())?;
    handle.sync_all()
}

fn register_message(public_key: &str) -> String {
    format!(
        "Khoá lệnh của board chưa được đăng ký trên hub. Thêm khoá công khai này vào keys.json của hub với id \"{COMMAND_ISSUER}\" và role \"command\", rồi thử lại:\n{public_key}"
    )
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The HTTPS client: no proxy (Node's fetch reads none) and Node's extra CA file trusted too.
fn http_client() -> Result<reqwest::Client, FleetError> {
    crate::voice::install_ring_provider();
    // https only: a redirect never takes the Bearer token to http (reqwest keeps it on a
    // same-host scheme change, Node's fetch does not).
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .timeout(FETCH_TIMEOUT);
    if let Some(file) = std::env::var_os("NODE_EXTRA_CA_CERTS") {
        // Node warns and goes on without an unreadable file; so does this.
        if let Ok(certs) =
            std::fs::read(file).map(|pem| reqwest::Certificate::from_pem_bundle(&pem))
        {
            builder = builder.tls_certs_merge(certs.unwrap_or_default());
        }
    }
    builder
        .build()
        .map_err(|_| FleetError::Other("fetch failed".to_owned()))
}

type Fetched = Result<Arc<Value>, FleetError>;

/// `createFleetHubClient` and `createFleetCommandService`: one per Rust host process.
pub(crate) struct HubClient {
    home: PathBuf,
    http: OnceLock<Result<reqwest::Client, FleetError>>,
    cache: Mutex<Option<(Instant, Arc<Value>)>>,
    in_flight: Mutex<Option<Arc<OnceCell<Fetched>>>>,
}

impl HubClient {
    pub(crate) fn new(home: PathBuf) -> Self {
        Self {
            home,
            http: OnceLock::new(),
            cache: Mutex::new(None),
            in_flight: Mutex::new(None),
        }
    }

    fn http(&self) -> Result<reqwest::Client, FleetError> {
        self.http.get_or_init(http_client).clone()
    }

    async fn config(&self) -> Result<FleetConfig, FleetError> {
        read_config(&config_path(&self.home))
            .await
            .ok_or(FleetError::Unavailable)
    }

    /// `fetchFleet`: the hub's answer, cached 15 s; concurrent callers share one request.
    pub(crate) async fn fetch_fleet(&self) -> Fetched {
        let config = self.config().await?;
        if let Some((at, response)) = lock(&self.cache).as_ref()
            && at.elapsed() < CACHE
        {
            return Ok(Arc::clone(response));
        }
        let cell =
            Arc::clone(lock(&self.in_flight).get_or_insert_with(|| Arc::new(OnceCell::new())));
        let result = cell
            .get_or_init(|| async {
                let fetched = self.fetch_from_hub(&config).await.map(Arc::new);
                if let Ok(response) = &fetched {
                    *lock(&self.cache) = Some((Instant::now(), Arc::clone(response)));
                }
                fetched
            })
            .await
            .clone();
        let mut slot = lock(&self.in_flight);
        if slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &cell))
        {
            *slot = None;
        }
        result
    }

    async fn get(&self, config: &FleetConfig, route: &str) -> Result<Value, FleetError> {
        let pem = tokio::fs::read_to_string(&config.key_path)
            .await
            .map_err(|error| FleetError::Other(error.to_string()))?;
        let token = sign_token(&pem, now_ms(), "board", "read")?;
        let url = config
            .hub
            .join(route)
            .map_err(|error| FleetError::Other(error.to_string()))?;
        let response = self
            .http()?
            .get(url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| FleetError::Other("fetch failed".to_owned()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(FleetError::Other(format!(
                "Fleet hub responded with {}.",
                status.as_u16()
            )));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| FleetError::Other("fetch failed".to_owned()))?;
        serde_json::from_slice(&bytes).map_err(|error| FleetError::Other(error.to_string()))
    }

    async fn fetch_from_hub(&self, config: &FleetConfig) -> Result<Value, FleetError> {
        let payload = self.get(config, "/v1/fleet").await?;
        let valid = payload.get("now").is_some_and(Value::is_number)
            && payload.get("machines").is_some_and(Value::is_array);
        if !valid {
            return Err(FleetError::Other(
                "Fleet hub returned an invalid response.".to_owned(),
            ));
        }
        Ok(payload)
    }

    /// `commands.queue`: one remote command, signed with the board's command key.
    pub(crate) async fn queue(&self, command: &Value) -> Result<String, FleetError> {
        let config = self.config().await?;
        let file = self
            .home
            .join(".pixel-agents")
            .join("fleet-command-key.pem");
        let (pem, created) = tokio::task::spawn_blocking(move || ensure_command_key(&file))
            .await
            .map_err(|error| FleetError::Other(error.to_string()))??;
        if created {
            let message = register_message(&public_key_pem(&pem)?);
            println!("[Pixel Agents] {message}");
            return Err(FleetError::CommandKey(message));
        }
        let token = sign_token(&pem, now_ms(), COMMAND_ISSUER, "command")?;
        let url = config
            .hub
            .join("/v1/commands")
            .map_err(|error| FleetError::Other(error.to_string()))?;
        let response = self
            .http()?
            .post(url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .body(command.to_string())
            .send()
            .await
            .map_err(|_| FleetError::Other("fetch failed".to_owned()))?;
        let status = response.status().as_u16();
        if status == 401 {
            return Err(FleetError::CommandKey(register_message(&public_key_pem(
                &pem,
            )?)));
        }
        let ok = response.status().is_success();
        let body: Value = response
            .bytes()
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        if !ok {
            let reason = body
                .get("error")
                .and_then(Value::as_str)
                .map_or_else(|| format!("HTTP {status}"), str::to_owned);
            return Err(FleetError::Other(format!("Hub từ chối lệnh: {reason}")));
        }
        body.get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| FleetError::Other("Hub trả về phản hồi lệnh không hợp lệ.".to_owned()))
    }

    /// `commands.history`: the hub's command rows, as the board shows them.
    pub(crate) async fn history(&self) -> Result<Vec<Value>, FleetError> {
        let config = self.config().await?;
        let body = self.get(&config, "/v1/commands").await?;
        let commands = body
            .get("commands")
            .and_then(Value::as_array)
            .filter(|_| body.is_object())
            .ok_or_else(|| {
                FleetError::Other("Fleet hub returned an invalid response.".to_owned())
            })?;
        Ok(commands.iter().filter_map(command_row).collect())
    }
}

const COMMAND_STATES: [&str; 6] = [
    "queued",
    "delivered",
    "success",
    "failed",
    "refused",
    "expired",
];

/// `toRow`.
fn command_row(value: &Value) -> Option<Value> {
    let entry = value.as_object()?;
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let (id, machine, verb, state) = (text("id")?, text("target")?, text("verb")?, text("state")?);
    if !COMMAND_STATES.contains(&state) {
        return None;
    }
    let created = entry.get("created_at").filter(|value| value.is_number())?;
    let empty = Map::new();
    let args = entry
        .get("args")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let result = entry
        .get("result")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut row =
        json!({ "id": id, "machine": machine, "verb": verb, "state": state, "createdAt": created });
    if let Some(path) = args.get("path").filter(|value| value.is_string()) {
        row["path"] = path.clone();
    }
    if let Some(branch) = args.get("branch").filter(|value| value.is_string()) {
        row["branch"] = branch.clone();
    }
    if let Some(finished) = entry.get("finished_at").filter(|value| value.is_number()) {
        row["finishedAt"] = finished.clone();
    }
    if let Some(detail) = result
        .get("detail")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        row["detail"] = Value::from(detail);
    }
    Some(row)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
