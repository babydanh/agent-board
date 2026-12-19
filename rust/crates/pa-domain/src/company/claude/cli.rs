//! The Claude Code CLI facts the board depends on: argv for an item run and for a one-shot turn,
//! the auth status reading, the stream-json lines and a turn's JSON output (port of
//! `server/src/company/claudeCode/claudeCli.ts`). Pure: no IO and no process.

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

/// The program name, spawned without a shell and found on PATH like Node's `spawn('claude')`.
pub const COMMAND: &str = "claude";

/// The argv of the auth probe.
pub const AUTH_ARGS: [&str; 2] = ["auth", "status"];

/// An MCP config with no server, so a turn loads none of the user's servers.
pub const NO_MCP_CONFIG: &str = r#"{"mcpServers":{}}"#;

/// Commands an item run may never run, whatever the permission mode or the allowlist says.
pub const DENIED_TOOLS: [&str; 8] = [
    "Bash(git push*)",
    "Bash(git reset --hard*)",
    "Bash(git stash*)",
    "Bash(git clean*)",
    "Bash(git checkout -- *)",
    "Bash(git restore*)",
    "Bash(git branch -D*)",
    "Bash(git worktree remove*)",
];

/// Longest progress text kept, in characters.
const PROGRESS_MAX_CHARS: usize = 300;
/// Longest reason a failed turn carries, in characters.
const TURN_REASON_MAX_CHARS: usize = 300;

const NO_RESULT_REASON: &str = "Claude Code không trả về kết quả.";
const EMPTY_RESULT_REASON: &str = "Claude Code trả về rỗng.";
const ERROR_RESULT_REASON: &str = "Claude Code gặp lỗi.";

/// What the auth probe concluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthState {
    /// Not checked, or the probe could not run.
    Unknown,
    /// The program is not installed.
    Missing,
    /// Installed, not signed in.
    SignedOut,
    /// Signed in with a real auth method.
    SignedIn,
}

impl AuthState {
    /// The wire name of the state.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Missing => "missing",
            Self::SignedOut => "signed_out",
            Self::SignedIn => "signed_in",
        }
    }
}

/// One item run: an editing run or a read-only run, opening or resuming one session.
#[derive(Debug, Clone, Copy)]
pub struct RunArgs<'a> {
    /// An editing run (true) or a read-only run, which always plans.
    pub edit: bool,
    /// The permission mode of an editing run.
    pub permission: &'a str,
    /// Tool patterns an editing run may use without asking.
    pub allowed_tools: &'a [String],
    /// The Claude session id.
    pub session_id: &'a str,
    /// `--resume` continues the session; otherwise `--session-id` opens it.
    pub resume: bool,
    /// The subagent to run as.
    pub agent: Option<&'a str>,
    /// `--max-turns`, already formatted.
    pub max_turns: &'a str,
    /// `--max-budget-usd`, already formatted.
    pub max_budget_usd: &'a str,
    /// The `--mcp-config` file; its JSON never goes in argv.
    pub mcp_config_path: &'a str,
}

/// The argv for one item run: permission prompts off, only the config file's MCP servers, the
/// denied tools, then the allowlist, the agent and the session flag. The prompt goes on stdin.
#[must_use]
pub fn run_args(args: &RunArgs<'_>) -> Vec<String> {
    let mut command: Vec<String> = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--permission-prompts",
        "none",
        "--permission-mode",
        if args.edit { args.permission } else { "plan" },
        "--max-turns",
        args.max_turns,
        "--max-budget-usd",
        args.max_budget_usd,
        "--strict-mcp-config",
        "--mcp-config",
        args.mcp_config_path,
        "--disallowedTools",
    ]
    .iter()
    .map(|item| (*item).to_owned())
    .collect();
    command.extend(DENIED_TOOLS.iter().map(|tool| (*tool).to_owned()));
    if args.edit && !args.allowed_tools.is_empty() {
        command.push("--allowedTools".to_owned());
        command.extend(args.allowed_tools.iter().cloned());
    }
    if let Some(agent) = args.agent {
        command.push("--agent".to_owned());
        command.push(agent.to_owned());
    }
    command.push(
        if args.resume {
            "--resume"
        } else {
            "--session-id"
        }
        .to_owned(),
    );
    command.push(args.session_id.to_owned());
    command
}

/// The argv for one leader or judge turn: print mode, no tools, no MCP server, no saved session and
/// one answer checked against the schema. The prompt goes on stdin.
#[must_use]
pub fn turn_args(model: &str, schema_json: &str) -> Vec<String> {
    [
        "-p",
        "--tools",
        "",
        "--strict-mcp-config",
        "--mcp-config",
        NO_MCP_CONFIG,
        "--disallowedTools",
        "mcp__*",
        "--no-session-persistence",
        "--disable-slash-commands",
        "--output-format",
        "json",
        "--json-schema",
        schema_json,
        "--model",
        model,
        "--max-turns",
        "2",
    ]
    .iter()
    .map(|item| (*item).to_owned())
    .collect()
}

/// Reads the auth probe's outcome from `claude auth status`: only `loggedIn` and `authMethod` of
/// the JSON decide. No exit code (a killed probe) or output that is not a JSON object is unknown.
#[must_use]
pub fn parse_auth_status(exit_code: Option<i32>, stdout: &str) -> AuthState {
    if exit_code.is_none() {
        return AuthState::Unknown;
    }
    let Ok(Value::Object(record)) = serde_json::from_str::<Value>(stdout.trim()) else {
        return AuthState::Unknown;
    };
    let method_ok = record
        .get("authMethod")
        .and_then(Value::as_str)
        .is_some_and(|method| !method.is_empty() && method != "none");
    if record.get("loggedIn") == Some(&Value::Bool(true)) && method_ok {
        AuthState::SignedIn
    } else {
        AuthState::SignedOut
    }
}

/// The Vietnamese status line the board shows for an auth state.
#[must_use]
pub fn status_label(state: AuthState) -> &'static str {
    match state {
        AuthState::Missing => "Claude Code: chưa cài",
        AuthState::SignedOut => "Claude Code: chưa đăng nhập — chạy `claude` để đăng nhập",
        AuthState::SignedIn => "Claude Code: đã đăng nhập (gói Claude)",
        AuthState::Unknown => "Claude Code: chưa kiểm tra",
    }
}

/// One event read from a stream-json line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// The session opened.
    Init {
        /// The session id the CLI reports.
        session_id: Option<String>,
    },
    /// The latest assistant text, or the tool a tool-use block names.
    Progress {
        /// The progress line, at most 300 characters.
        text: String,
    },
    /// The run's result.
    Result {
        /// `is_error` is true.
        is_error: bool,
        /// The result subtype.
        subtype: String,
        /// The result text.
        result_text: String,
        /// The session id the CLI reports.
        session_id: Option<String>,
        /// How many tool uses were denied.
        permission_denials: usize,
    },
}

/// Reads one stream-json line. Unknown and malformed lines read as nothing.
#[must_use]
pub fn parse_stream_line(line: &str) -> Option<StreamEvent> {
    let Value::Object(record) = serde_json::from_str::<Value>(line.trim()).ok()? else {
        return None;
    };
    let field = |key: &str| record.get(key).and_then(Value::as_str).map(str::to_owned);
    match record.get("type").and_then(Value::as_str)? {
        "system" => (field("subtype").as_deref() == Some("init")).then(|| StreamEvent::Init {
            session_id: field("session_id"),
        }),
        "assistant" => assistant_progress(record.get("message")?),
        "result" => Some(StreamEvent::Result {
            is_error: record.get("is_error") == Some(&Value::Bool(true)),
            subtype: field("subtype").unwrap_or_default(),
            result_text: field("result").unwrap_or_default(),
            session_id: field("session_id"),
            permission_denials: record
                .get("permission_denials")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
        }),
        _ => None,
    }
}

fn assistant_progress(message: &Value) -> Option<StreamEvent> {
    let mut progress: Option<String> = None;
    for block in message.get("content")?.as_array()? {
        let text = block.get("text").and_then(Value::as_str);
        match (block.get("type").and_then(Value::as_str), text) {
            (Some("text"), Some(text)) if !text.trim().is_empty() => {
                progress = Some(text.trim().to_owned());
            }
            (Some("tool_use"), _) => {
                if let Some(name) = block.get("name").and_then(Value::as_str) {
                    progress = Some(format!("Dùng công cụ: {name}"));
                }
            }
            _ => {}
        }
    }
    progress.map(|text| StreamEvent::Progress {
        text: clip_text(&text, PROGRESS_MAX_CHARS),
    })
}

/// The structured answer of a turn result, kept as its own text so its key order survives.
#[derive(Deserialize)]
struct StructuredOutput<'a> {
    #[serde(borrow)]
    structured_output: Option<&'a RawValue>,
}

/// Reads a one-shot turn's output: the last result object is the answer. An error result gives its
/// text as the reason. A validated `structured_output` is the answer as compact JSON, in the order
/// the CLI printed it; otherwise the trimmed `result` text is.
///
/// # Errors
/// The reason the turn has no answer.
pub fn parse_turn_output(stdout: &str) -> Result<String, String> {
    let Some(record) = turn_result_text(stdout) else {
        return Err(NO_RESULT_REASON.to_owned());
    };
    let value: Value = serde_json::from_str(&record).map_err(|_| NO_RESULT_REASON.to_owned())?;
    let result_text = value
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if value.get("is_error") == Some(&Value::Bool(true)) {
        let reason = if result_text.is_empty() {
            ERROR_RESULT_REASON
        } else {
            result_text
        };
        return Err(clip_text(reason, TURN_REASON_MAX_CHARS));
    }
    let structured = serde_json::from_str::<StructuredOutput<'_>>(&record)
        .ok()
        .and_then(|found| found.structured_output);
    if let Some(raw) = structured {
        return Ok(minify_json(raw.get()));
    }
    if result_text.is_empty() {
        return Err(EMPTY_RESULT_REASON.to_owned());
    }
    Ok(result_text.to_owned())
}

/// The text of the last result object of a turn's output: the last non-empty line that parses to a
/// result or, when the whole output is one multi-line JSON document (or array), from that.
fn turn_result_text(stdout: &str) -> Option<String> {
    if let Some(line) = stdout
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| is_turn_result(line))
    {
        return Some(line.to_owned());
    }
    let whole = stdout.trim();
    if let Ok(items) = serde_json::from_str::<Vec<&RawValue>>(whole) {
        return items
            .iter()
            .rev()
            .map(|item| item.get())
            .find(|item| is_turn_result(item))
            .map(str::to_owned);
    }
    is_turn_result(whole).then(|| whole.to_owned())
}

fn is_turn_result(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_ok_and(|value| {
        value.is_object() && value.get("type").and_then(Value::as_str) == Some("result")
    })
}

/// JSON text without the whitespace outside its strings; key order and escapes are kept.
pub(super) fn minify_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for character in text.chars() {
        if in_string {
            out.push(character);
            match (escaped, character) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
        } else if !character.is_ascii_whitespace() {
            in_string = character == '"';
            out.push(character);
        }
    }
    out
}

/// Trims text to at most `max` characters (code points), never splitting a surrogate pair. Text
/// that already fits (in UTF-16 units, as Node counts) comes back as it is.
#[must_use]
pub fn clip_text(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
        return text.to_owned();
    }
    text.chars().take(max).collect()
}
