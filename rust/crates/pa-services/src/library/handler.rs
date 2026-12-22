//! Runs one library request and builds its replies (port of `server/src/library/handler.ts`).

use std::sync::Arc;

use pa_rpc::Hub;
use serde_json::{Value, json};

use super::error::{FALLBACK_REQUEST_ID, LibraryError, OPERATION_FAILED_REASON};
use super::{accounts, mcp, roles, skills, storage};
use std::path::PathBuf;
use std::time::Duration;

/// How long a reverse call into Node may take.
const REVERSE_TIMEOUT: Duration = Duration::from_secs(30);
const STORAGE_KINDS: [&str; 4] = ["workItems", "sessions", "openViking", "proofs"];

/// `requestId` of a message, or the all-zero fallback.
pub(crate) fn request_id(msg: &Value) -> String {
    msg.get("requestId")
        .and_then(Value::as_str)
        .unwrap_or(FALLBACK_REQUEST_ID)
        .to_owned()
}

fn string_field<'a>(msg: &'a Value, key: &str) -> &'a str {
    msg.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `errorMessage`: the reply of the failed request, in the type its caller waits for.
pub(crate) fn error_message(msg: &Value, request_id: &str, reason: &str) -> Value {
    let result = |command: &str| json!({"type": "libraryCommandResult", "requestId": request_id, "command": command, "ok": false, "reason": reason});
    match string_field(msg, "type") {
        "librarySnapshotRequest" => match string_field(msg, "section") {
            "accounts" => {
                json!({"type": "libraryAccountsSnapshot", "requestId": request_id, "accounts": [], "reason": reason})
            }
            "skills" => {
                json!({"type": "librarySkillsSnapshot", "requestId": request_id, "skills": [], "reason": reason})
            }
            "mcp" => {
                json!({"type": "libraryMcpSnapshot", "requestId": request_id, "servers": [], "reason": reason})
            }
            "claudeRoles" => {
                json!({"type": "libraryClaudeRolesSnapshot", "requestId": request_id, "roles": [], "reason": reason})
            }
            _ => {
                json!({"type": "libraryStorageSearchResult", "requestId": request_id, "kind": "workItems", "results": [], "reason": reason})
            }
        },
        "librarySkillPreviewRequest" => {
            let mut reply = json!({
                "type": "librarySkillPreview",
                "requestId": request_id,
                "id": string_field(msg, "id"),
                "content": "",
                "truncated": false,
                "reason": reason,
            });
            if let Some(source) = msg.get("sourceId").and_then(Value::as_str) {
                reply["sourceId"] = json!(source);
            }
            reply
        }
        "libraryStorageSearchRequest" => {
            let kind = msg
                .get("kind")
                .and_then(Value::as_str)
                .filter(|kind| STORAGE_KINDS.contains(kind));
            json!({"type": "libraryStorageSearchResult", "requestId": request_id, "kind": kind.unwrap_or("workItems"), "results": [], "reason": reason})
        }
        "libraryWorkItemRestore" => result("restoreWorkItem"),
        "libraryAccountLogin" => result("login"),
        "libraryClaudeRoleSet" => result("setClaudeRole"),
        "librarySkillModeSet" => result("setSkillMode"),
        _ => result("checkMcp"),
    }
}

/// The state of the library that lives as long as the host process (Node keeps it in module
/// variables): caches, check statuses, proof ids.
#[derive(Debug)]
pub(crate) struct State {
    pub(crate) accounts: accounts::Accounts,
    pub(crate) skills: skills::Skills,
    pub(crate) mcp: mcp::Mcp,
    pub(crate) proofs: storage::Proofs,
    pub(crate) cmd_exe: PathBuf,
}

impl State {
    /// Forgets what Node's module state would lose with a Node restart.
    pub(crate) fn clear(&self) {
        self.accounts.clear();
        self.skills.clear();
        self.mcp.clear();
        self.proofs.clear();
    }
}

fn home() -> String {
    std::env::home_dir()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Runs blocking file and database work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, LibraryError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(LibraryError::other)
}

/// The archive of the work items, which Node owns: both calls go to its registered services.
struct Archive<'a> {
    hub: &'a Hub,
}

impl Archive<'_> {
    async fn items(&self) -> Result<Vec<Value>, LibraryError> {
        let items = self
            .hub
            .call("library.workItemArchive", json!({}), REVERSE_TIMEOUT)
            .await
            .map_err(LibraryError::other)?;
        Ok(items.as_array().cloned().unwrap_or_default())
    }

    async fn restore(&self, id: &str) -> Result<(), LibraryError> {
        let restored = self
            .hub
            .call(
                "library.workItemRestore",
                json!({"id": id}),
                REVERSE_TIMEOUT,
            )
            .await
            .map_err(LibraryError::other)?;
        if restored == Value::Bool(true) {
            Ok(())
        } else {
            Err(LibraryError::user(
                "Không tìm thấy việc đã lưu trữ để khôi phục.",
            ))
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0))
}

/// `searchStorage`: `None` for a kind it does not know (the reply then has no `results`).
async fn search_storage(
    state: &Arc<State>,
    hub: &Hub,
    request: &Value,
) -> Result<Option<Vec<Value>>, LibraryError> {
    let query_text = |request: &Value| match request.get("query") {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(LibraryError::other("query is not a string")),
    };
    match string_field(request, "kind") {
        "workItems" => {
            let query = storage::filter_text(request, "query")?;
            let repo = storage::filter_text(request, "repo")?;
            let items = Archive { hub }.items().await?;
            let kept = storage::filter_archived(&items, &query, &repo, now_ms());
            Ok(Some(kept.iter().map(storage::work_item_result).collect()))
        }
        "sessions" => {
            let (request, home) = (request.clone(), home());
            blocking(move || storage::search_sessions(&home, &request))
                .await?
                .map(Some)
        }
        "openViking" => storage::search_open_viking(&query_text(request)?)
            .await
            .map(Some),
        "proofs" => {
            let query = query_text(request)?;
            let state = Arc::clone(state);
            blocking(move || state.proofs.search(&query))
                .await?
                .map(Some)
        }
        _ => Ok(None),
    }
}

/// Runs `msg` and pushes its replies onto `replies` one by one (a failure after the first reply
/// leaves that reply in place, as Node sends it before the failing step).
pub(crate) async fn process(
    state: &Arc<State>,
    hub: &Hub,
    msg: &Value,
    id: &str,
    replies: &mut Vec<Value>,
    logs: &mut Vec<String>,
) -> Result<(), LibraryError> {
    let refresh = msg.get("refresh") == Some(&Value::Bool(true));
    match string_field(msg, "type") {
        "librarySnapshotRequest" => snapshot(state, hub, msg, id, refresh, replies, logs).await,
        "librarySkillPreviewRequest" => {
            let skill_id = string_field(msg, "id");
            let source = msg.get("sourceId").and_then(Value::as_str);
            let preview = state.skills.preview(skill_id, source)?;
            let mut reply = json!({"type": "librarySkillPreview", "requestId": id, "id": skill_id});
            if let Some(source) = source.filter(|text| !text.is_empty()) {
                reply["sourceId"] = json!(source);
            }
            reply["content"] = json!(preview.content);
            reply["truncated"] = json!(preview.truncated);
            replies.push(reply);
            Ok(())
        }
        "libraryStorageSearchRequest" => {
            let results = search_storage(state, hub, msg).await?;
            let mut reply = json!({"type": "libraryStorageSearchResult", "requestId": id});
            if let Some(kind) = msg.get("kind") {
                reply["kind"] = kind.clone();
            }
            if let Some(results) = results {
                reply["results"] = json!(results);
            }
            replies.push(reply);
            Ok(())
        }
        "libraryWorkItemRestore" => {
            let target = string_field(msg, "workItemId");
            Archive { hub }.restore(target).await?;
            replies.push(command_ok(id, "restoreWorkItem", target));
            Ok(())
        }
        "libraryAccountLogin" => {
            let tool = string_field(msg, "tool");
            let provider = msg.get("provider").and_then(Value::as_str);
            accounts::open_login(&home(), state.cmd_exe.clone(), tool, provider).await?;
            replies.push(command_ok(id, "login", tool));
            Ok(())
        }
        "libraryMcpCheckRequest" => {
            let name = string_field(msg, "name");
            logs.extend(state.mcp.check(&home(), name).await?);
            replies.push(command_ok(id, "checkMcp", name));
            Ok(())
        }
        "libraryClaudeRoleSet" => {
            let request = msg.clone();
            let home = home();
            let home_for_set = home.clone();
            blocking(move || roles::set_claude_role(&home_for_set, &request)).await??;
            let mut done = json!({"type": "libraryCommandResult", "requestId": id, "command": "setClaudeRole", "ok": true});
            if let Some(name) = msg.get("name") {
                done["target"] = name.clone();
            }
            replies.push(done);
            let roles = blocking(move || roles::try_scan(&home)).await??;
            replies.push(
                json!({"type": "libraryClaudeRolesSnapshot", "requestId": id, "roles": roles}),
            );
            Ok(())
        }
        "librarySkillModeSet" => {
            let names: Vec<String> =
                msg.get("names")
                    .and_then(Value::as_array)
                    .map_or_else(Vec::new, |items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_owned))
                            .collect()
                    });
            if msg.get("mode").and_then(Value::as_str) != Some("name-only") || names.is_empty() {
                return Err(LibraryError::user("Yêu cầu đổi chế độ skill không hợp lệ."));
            }
            let home = home();
            let changed = blocking(move || skills::set_claude_skill_mode(&home, &names)).await??;
            state.skills.invalidate();
            replies.push(command_ok(id, "setSkillMode", &changed.join(", ")));
            Ok(())
        }
        _ => Ok(()),
    }
}

fn command_ok(id: &str, command: &str, target: &str) -> Value {
    json!({"type": "libraryCommandResult", "requestId": id, "command": command, "ok": true, "target": target})
}

async fn snapshot(
    state: &Arc<State>,
    hub: &Hub,
    msg: &Value,
    id: &str,
    refresh: bool,
    replies: &mut Vec<Value>,
    logs: &mut Vec<String>,
) -> Result<(), LibraryError> {
    let home = home();
    match string_field(msg, "section") {
        "accounts" => {
            let accounts = state.accounts.read(&home, refresh).await;
            replies.push(
                json!({"type": "libraryAccountsSnapshot", "requestId": id, "accounts": accounts}),
            );
        }
        "skills" => {
            let list = state.skills.read(&home, refresh).await;
            let mut reply =
                json!({"type": "librarySkillsSnapshot", "requestId": id, "skills": list});
            if let Some(reason) = state.skills.reason().filter(|text| !text.is_empty()) {
                reply["reason"] = json!(reason);
            }
            replies.push(reply);
        }
        "claudeRoles" => {
            let roles = blocking(move || roles::try_scan(&home)).await??;
            replies.push(
                json!({"type": "libraryClaudeRolesSnapshot", "requestId": id, "roles": roles}),
            );
        }
        "mcp" => {
            let read = state.mcp.read(&home).await;
            logs.extend(read.warnings.iter().cloned());
            let mut reply =
                json!({"type": "libraryMcpSnapshot", "requestId": id, "servers": read.servers});
            if let Some(reason) = state.mcp.reason() {
                reply["reason"] = json!(reason);
            }
            replies.push(reply);
        }
        "storage" => {
            let request = json!({"kind": "workItems", "query": "", "refresh": refresh});
            let results = search_storage(state, hub, &request)
                .await?
                .unwrap_or_default();
            replies.push(json!({"type": "libraryStorageSearchResult", "requestId": id, "kind": "workItems", "results": results}));
        }
        _ => {}
    }
    Ok(())
}

/// The reply for a failed request: a sentence of `LibraryUserError`, else the generic reason.
pub(crate) fn failure_reply(msg: &Value, id: &str, error: &LibraryError) -> Value {
    let reason = match error {
        LibraryError::User(sentence) => sentence.as_str(),
        LibraryError::Other(_) => OPERATION_FAILED_REASON,
    };
    error_message(msg, id, reason)
}
