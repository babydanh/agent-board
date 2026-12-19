//! The accounts page: Claude Code and agy through their CLIs, omp through its credentials database
//! (port of `server/src/library/accounts.ts`). Only display-safe metadata is read: the credential
//! payload column is never selected.

use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};

use super::error::LibraryError;
use super::exec::{self, ExecError};
use super::jsre::{WS, number_to_string, re, split_lines, trim_js};
use super::paths;

const ACCOUNT_CACHE: Duration = Duration::from_secs(60);
const AGY_MODELS_TIMEOUT: Duration = Duration::from_secs(20);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT: usize = 1024 * 1024;

/// Display-safe credential metadata only; the credential payload is never selected.
const OMP_CREDENTIALS_SQL: &str = "
  SELECT c.provider, c.credential_type, c.disabled_cause, c.updated_at,
         b.blocked_until_ms
  FROM auth_credentials AS c
  LEFT JOIN auth_credential_blocks AS b ON b.credential_id = c.id
";

/// `maskAccountEmail`.
pub(crate) fn mask_email(email: &str) -> Option<String> {
    let separator = email.rfind('@')?;
    let ends_with_at = separator + 1 == email.len();
    if separator == 0 || ends_with_at {
        return None;
    }
    let head: String = email[..separator].chars().take(2).collect();
    Some(format!("{head}***{}", &email[separator..]))
}

/// `mapClaudeStatus`: the fields of `claude auth status --json` that are safe to show.
pub(crate) fn map_claude_status(output: &str) -> Result<Map<String, Value>, LibraryError> {
    let unreadable = || LibraryError::other("Không đọc được trạng thái Claude Code.");
    let parsed: Value = serde_json::from_str(output).map_err(|_| unreadable())?;
    let status = parsed.as_object().ok_or_else(unreadable)?;
    let logged_in = status
        .get("loggedIn")
        .and_then(Value::as_bool)
        .ok_or_else(unreadable)?;
    let mut mapped = Map::new();
    mapped.insert("loggedIn".to_owned(), Value::Bool(logged_in));
    for key in ["authMethod", "subscriptionType", "orgName"] {
        if let Some(text) = status.get(key).and_then(Value::as_str) {
            mapped.insert(key.to_owned(), json!(text));
        }
    }
    if let Some(email) = status
        .get("email")
        .and_then(Value::as_str)
        .and_then(mask_email)
    {
        mapped.insert("email".to_owned(), json!(email));
    }
    Ok(mapped)
}

static TABLE_RULE: LazyLock<Regex> = LazyLock::new(|| re(r"^[-|+ ]+$"));
static MODEL_HEADER: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?i)^model(?:[{WS}]|$)")));
static OMP_PROVIDER: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-z0-9-]+$"));

/// `mapAgyModels`: the number of model rows `agy models` printed.
pub(crate) fn map_agy_models(output: &str) -> usize {
    split_lines(output)
        .into_iter()
        .map(trim_js)
        .filter(|line| {
            !line.is_empty() && !TABLE_RULE.is_match(line) && !MODEL_HEADER.is_match(line)
        })
        .count()
}

/// `isValidOmpProvider`.
pub(crate) fn is_valid_omp_provider(provider: &str) -> bool {
    OMP_PROVIDER.is_match(provider)
}

fn open_database(path: &str) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

fn sql_to_json(value: rusqlite::types::ValueRef<'_>) -> Value {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
        ValueRef::Null | ValueRef::Blob(_) => Value::Null,
    }
}

/// The text `String(value)` gives for a column value.
fn column_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number_to_string(number.as_f64().unwrap_or(0.0)),
        other => other.to_string(),
    }
}

fn omp_rows(path: &str) -> rusqlite::Result<Vec<[Value; 5]>> {
    let database = open_database(path)?;
    let mut statement = database.prepare(OMP_CREDENTIALS_SQL)?;
    let rows = statement.query_map([], |row| {
        Ok([0, 1, 2, 3, 4].map(|at| row.get_ref(at).map_or(Value::Null, sql_to_json)))
    })?;
    rows.collect()
}

/// `readOmpAccount`.
pub(crate) fn omp_account(database: &str) -> Value {
    let Ok(rows) = omp_rows(database) else {
        return json!({
            "tool": "omp",
            "loggedIn": false,
            "reason": "Không tìm thấy hoặc không thể đọc cơ sở dữ liệu xác thực omp.",
            "providers": [],
            "credentials": [],
        });
    };
    let mut credentials = Vec::new();
    let mut providers: Vec<Value> = Vec::new();
    let mut logged_in = false;
    let mut latest = String::new();
    for [
        provider,
        credential_type,
        disabled_cause,
        updated_at,
        blocked_until,
    ] in rows
    {
        let disabled = !disabled_cause.is_null();
        let mut credential = json!({
            "provider": provider,
            "credentialType": credential_type,
            "disabled": disabled,
            "updatedAt": column_text(&updated_at),
        });
        if disabled {
            credential["disabledCause"] = disabled_cause;
        }
        if !blocked_until.is_null() {
            credential["blockedUntilMs"] = blocked_until;
        }
        logged_in |= !disabled;
        if !providers.contains(&provider) {
            providers.push(provider);
        }
        let updated = column_text(&updated_at);
        if updated > latest {
            latest = updated;
        }
        credentials.push(credential);
    }
    json!({
        "tool": "omp",
        "loggedIn": logged_in,
        "providers": providers,
        "credentials": credentials,
        "updatedAt": latest,
    })
}

/// The providers with a credential in omp's database (`readOmpProviders`).
fn omp_providers(database: &str) -> rusqlite::Result<Vec<String>> {
    let connection = open_database(database)?;
    let mut statement = connection.prepare("SELECT provider FROM auth_credentials")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let all: Vec<String> = rows.collect::<rusqlite::Result<_>>()?;
    Ok(all
        .into_iter()
        .filter(|provider| is_valid_omp_provider(provider))
        .collect())
}

fn omp_database(home: &str) -> String {
    paths::join(home, &[".omp", "agent", "agent.db"])
}

async fn claude_account() -> Value {
    let failed = json!({
        "tool": "claude",
        "loggedIn": false,
        "reason": "Không tìm thấy lệnh Claude Code hoặc không thể đọc trạng thái đăng nhập.",
    });
    let args = ["auth", "status", "--json"];
    let Ok(result) = exec::run("claude", &args, COMMAND_TIMEOUT, MAX_OUTPUT).await else {
        return failed;
    };
    if result.code != 0 {
        return json!({
            "tool": "claude",
            "loggedIn": false,
            "reason": "Không thể đọc trạng thái đăng nhập Claude Code.",
        });
    }
    match map_claude_status(&result.stdout) {
        Ok(mut status) => {
            status.insert("tool".to_owned(), json!("claude"));
            Value::Object(status)
        }
        Err(_) => failed,
    }
}

async fn agy_account() -> Value {
    match exec::run("agy", &["models"], AGY_MODELS_TIMEOUT, MAX_OUTPUT).await {
        Err(_) => json!({
            "tool": "agy",
            "loggedIn": false,
            "reason": "Không tìm thấy lệnh agy hoặc lệnh đã hết thời gian chờ.",
        }),
        Ok(result) if result.code != 0 => json!({
            "tool": "agy",
            "loggedIn": false,
            "reason": "Không thể đọc danh sách model agy.",
        }),
        Ok(result) => match map_agy_models(&result.stdout) {
            0 => json!({"tool": "agy", "loggedIn": false}),
            model_count => json!({"tool": "agy", "loggedIn": true, "modelCount": model_count}),
        },
    }
}

/// The accounts list of the page, cached for a minute (per host process, like Node's module state).
#[derive(Debug, Default)]
pub(crate) struct Accounts {
    cache: Mutex<Option<(Vec<Value>, Instant)>>,
}

impl Accounts {
    /// `readAccounts(refresh)`.
    pub(crate) async fn read(&self, home: &str, refresh: bool) -> Vec<Value> {
        if !refresh {
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((accounts, at)) = cache
                .as_ref()
                .filter(|(_, at)| at.elapsed() < ACCOUNT_CACHE)
            {
                let _ = at;
                return accounts.clone();
            }
        }
        let database = omp_database(home);
        let omp = async { tokio::task::spawn_blocking(move || omp_account(&database)).await };
        let (claude, agy, omp) = tokio::join!(claude_account(), agy_account(), omp);
        let omp = omp.unwrap_or_else(|_| omp_account(""));
        let accounts = vec![claude, agy, omp];
        *self.cache.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((accounts.clone(), Instant::now()));
        accounts
    }

    /// Forgets the cached list (a Node generation ended: a Node restart cleared it too).
    pub(crate) fn clear(&self) {
        *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// `openLogin(tool, provider)`: a console window running the tool's login (Windows only).
pub(crate) async fn open_login(
    home: &str,
    cmd_exe: PathBuf,
    tool: &str,
    provider: Option<&str>,
) -> Result<(), LibraryError> {
    if !cfg!(windows) {
        return Err(LibraryError::user(
            "Mở cửa sổ đăng nhập chỉ được hỗ trợ trên Windows.",
        ));
    }
    let args: Vec<String> = match tool {
        "claude" => ["claude", "auth", "login"].map(str::to_owned).to_vec(),
        "agy" => vec!["agy".to_owned()],
        "omp" => {
            let provider =
                provider.ok_or_else(|| LibraryError::user("Nhà cung cấp omp không hợp lệ."))?;
            let database = omp_database(home);
            let known = tokio::task::spawn_blocking(move || omp_providers(&database))
                .await
                .ok()
                .and_then(Result::ok)
                .ok_or_else(|| LibraryError::user("Không thể đọc danh sách nhà cung cấp omp."))?;
            if !is_valid_omp_provider(provider) || !known.iter().any(|name| name == provider) {
                return Err(LibraryError::user(
                    "Nhà cung cấp omp không có trong danh sách đã cấu hình.",
                ));
            }
            ["omp", "login", provider].map(str::to_owned).to_vec()
        }
        _ => return Err(LibraryError::user("Công cụ đăng nhập không hợp lệ.")),
    };
    let mut full: Vec<String> = ["/c", "start", "", "cmd", "/k"].map(str::to_owned).to_vec();
    full.extend(args);
    exec::run(&cmd_exe, &full, COMMAND_TIMEOUT, MAX_OUTPUT)
        .await
        .map(|_| ())
        .map_err(|error: ExecError| LibraryError::other(format!("{error:?}")))
}
