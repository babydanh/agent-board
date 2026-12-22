//! The per-folder half of the client command dispatcher (`run()` of
//! `clientCommands.ts`): reads and validations answered from the folder's
//! store and disk. Commands that need the coordinator's runtime (a run, a
//! commit through the coordinator queue) answer `engine_rust_pending`.
//!
//! Scope: stateless; one call per command, on one open folder.

use std::path::Path;

use base64::Engine as _;
use pa_domain::company::session_files::{
    OmpEnv, assert_omp_session_file_in, comparable_omp_path, list_omp_session_files,
    omp_session_dir_for_folder, omp_sessions_root,
};
use pa_domain::company::session_log::{is_session_log_id, read_session_log, session_log_directory};
use serde_json::{Map, Value, json};
use sha2::Digest as _;

use crate::company::error::{Failure, ok};
use crate::company::fields::{number, object, text};
use crate::company::folder::Folder;
use crate::company::os_fs::OsFs;
use crate::company::{chat, claude_log, coordinator, files};
use crate::ingress::{FALLBACK_REQUEST_ID, PENDING_CODE, PENDING_REASON};

const ARTIFACT_PAGE_BYTES: f64 = 64.0 * 1024.0;
const ATTACHMENT_MAX_BYTES: usize = 6 * 1024 * 1024;
const SESSION_LOG_DEFAULT_LIMIT: f64 = 200.0;
const SESSION_LOG_MAX_LIMIT: f64 = 500.0;
const SESSION_NAME_MAX: usize = 60;
const TERMINAL_MAX_COLS: f64 = 1000.0;
const TERMINAL_MAX_ROWS: f64 = 500.0;
const CONTRACT_DECISIONS: [&str; 2] = ["approve", "reject"];
const PROMPT_DELIVERIES: [&str; 3] = ["prompt", "steer", "follow_up"];
/// `COMPANY_MAX_PROMPT_BYTES`, checked on the UTF-8 bytes.
const MAX_PROMPT_BYTES: usize = 2 * 1024 * 1024;
const SESSION_ACTIONS: [&str; 7] = [
    "pause",
    "resume",
    "kill",
    "restart",
    "archive",
    "interrupt",
    "delete",
];

/// What a command needs besides its folder.
#[derive(Debug, Clone, Copy)]
pub struct Env<'a> {
    /// `dist/` of the board (OMP bridge, PTY helper, bundled OMP lookup).
    pub dist_dir: &'a Path,
    /// The home the namespaces and OMP sessions live under.
    pub home: &'a Path,
}

type Replies = Result<Vec<Value>, Failure>;

fn rid(request_id: Option<&str>) -> &str {
    request_id.unwrap_or(FALLBACK_REQUEST_ID)
}

fn pending() -> Failure {
    Failure::new(PENDING_CODE, PENDING_REASON)
}

/// JS `String(number)` for the integers a run epoch holds.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

/// Runs one routed command on `folder`; the replies to send, in order.
///
/// # Errors
/// The `companyCommandResult` failure Node would send.
pub async fn run(
    kind: &str,
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    match kind {
        "companySnapshotRequest" => Ok(vec![snapshot_reply(folder, request_id)]),
        "companyModelCatalogRequest" => {
            let entries = folder.runs.model_catalog(folder, env.dist_dir).await?;
            Ok(vec![
                json!({ "type": "companyModelCatalog", "requestId": rid(request_id), "entries": entries }),
            ])
        }
        "companyFileListRequest" => file_list(msg, request_id, folder),
        "companyFileReadRequest" => file_read(msg, request_id, folder),
        "companyArtifactRequest" => artifact(msg, request_id, folder),
        "companyAttachmentUpload" => attachment(msg, request_id, folder),
        "companySessionLogRequest" => session_log(msg, request_id, folder, env.home),
        "companyOmpSessionsRequest" => omp_sessions(request_id, folder, env),
        "companySessionResume" => resume(msg, request_id, folder, env).await,
        "terminalAttach" => terminal_attach(msg, folder),
        _ => run_coordinator(kind, msg, request_id, folder, env).await,
    }
}

/// The commands answered by the coordinator: validated here as `clientCommands.ts` does, then
/// run by [`coordinator`]; the ones that need a native run stay pending.
async fn run_coordinator(
    kind: &str,
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    match kind {
        "companyPromptSubmit" => prompt_submit(msg, request_id, folder, env).await,
        "companyContractDecision" => contract_decision(msg, request_id, folder, env.dist_dir).await,
        "companyQuestionAnswer" => question_answer(msg, request_id, folder, env).await,
        "companySessionControl" => session_control(msg, request_id, folder, env).await,
        "companySessionRename" => session_rename(msg, request_id, folder).await,
        "companySessionInfoRequest" => session_info(msg, request_id, folder).await,
        "companyPromptCancel" => prompt_cancel(msg, request_id, folder, env).await,
        "companySettingsUpdate" => settings_update(msg, request_id, folder, env).await,
        "companyChatNew" => {
            let id = chat::open_chat(folder, env.dist_dir, None, None, "chat", None).await?;
            Ok(vec![with_session(ok(request_id), &id)])
        }
        "terminalInput" | "terminalResize" | "terminalDetach" => Err(pending()),
        _ if kind.starts_with("companyWorkItem") || kind.starts_with("companySquad") => {
            Err(pending())
        }
        "companyCloudIssueClose" | "companyAgentRoleSet" => Err(pending()),
        _ => {
            let _ = request_id;
            Err(Failure::new(
                "company_unsupported_command",
                format!("Không hỗ trợ: {kind}"),
            ))
        }
    }
}

/// `snapshot()`'s first reply (work items and squad follow from their slices).
#[must_use]
pub fn snapshot_reply(folder: &Folder, request_id: Option<&str>) -> Value {
    json!({ "type": "companySnapshot", "requestId": rid(request_id), "snapshot": folder.snapshot(), "workspacePath": folder.path })
}

fn invalid_path() -> Failure {
    Failure::new(
        "invalid_path",
        "Cần có đường dẫn tương đối so với workspace.",
    )
}

fn file_list(msg: &Map<String, Value>, request_id: Option<&str>, folder: &Folder) -> Replies {
    let requested = text(msg, "path").ok_or_else(invalid_path)?;
    let entries = files::list(&folder.path, requested)?;
    Ok(vec![
        json!({ "type": "companyFileList", "requestId": rid(request_id), "path": requested, "entries": entries }),
    ])
}

fn file_read(msg: &Map<String, Value>, request_id: Option<&str>, folder: &Folder) -> Replies {
    let requested = text(msg, "path").ok_or_else(invalid_path)?;
    let offset = number(msg, "offset").unwrap_or(0.0);
    let limit = number(msg, "limit").unwrap_or(64.0 * 1024.0);
    let content = files::read(&folder.path, requested, offset, limit)?;
    Ok(vec![
        json!({ "type": "companyFileRead", "requestId": rid(request_id), "content": content }),
    ])
}

fn artifact(msg: &Map<String, Value>, request_id: Option<&str>, folder: &Folder) -> Replies {
    let id = text(msg, "artifactId").filter(|id| !id.is_empty());
    let offset = number(msg, "offset").unwrap_or(0.0);
    let limit = number(msg, "limit")
        .unwrap_or(ARTIFACT_PAGE_BYTES)
        .min(ARTIFACT_PAGE_BYTES);
    let id = id.ok_or_else(|| Failure::new("invalid_artifact_id", "Cần có artifactId."))?;
    let page = folder.store().read_artifact(id, offset, limit)?;
    Ok(vec![
        json!({ "type": "companyArtifactPage", "requestId": rid(request_id), "page": page }),
    ])
}

/// `Buffer.from(b64, 'base64')` that must round-trip, as Node checks it.
fn decode_attachment(data: &str) -> Option<Vec<u8>> {
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    let bytes = engine.decode(data.trim_end_matches('=')).ok()?;
    let again = base64::engine::general_purpose::STANDARD.encode(&bytes);
    (!bytes.is_empty() && again.trim_end_matches('=') == data.trim_end_matches('='))
        .then_some(bytes)
}

fn attachment(msg: &Map<String, Value>, request_id: Option<&str>, folder: &Folder) -> Replies {
    let (name, media, data) = (
        text(msg, "fileName"),
        text(msg, "mediaType"),
        text(msg, "dataBase64"),
    );
    let (Some(name), Some(media), Some(data)) = (
        name.filter(|n| !n.is_empty()),
        media.filter(|m| !m.is_empty()),
        data,
    ) else {
        return Err(Failure::new(
            "invalid_attachment",
            "Cần có fileName, mediaType và dataBase64.",
        ));
    };
    let bytes = decode_attachment(data).ok_or_else(|| {
        Failure::new(
            "invalid_attachment",
            "Payload tệp đính kèm không phải base64 hợp lệ.",
        )
    })?;
    if bytes.len() > ATTACHMENT_MAX_BYTES {
        return Err(Failure::new(
            "attachment_too_large",
            "Tệp đính kèm vượt quá hạn mức kích thước.",
        ));
    }
    let artifact_id = folder.store().write_artifact(&bytes, media)?;
    let sha256 = sha2::Sha256::digest(&bytes)
        .iter()
        .fold(String::new(), |mut hex, b| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{b:02x}");
            hex
        });
    let attachment = json!({ "artifactId": artifact_id, "fileName": name, "mediaType": media, "byteLength": bytes.len(), "sha256": sha256 });
    Ok(vec![
        json!({ "type": "companyAttachmentUploaded", "requestId": rid(request_id), "attachment": attachment }),
    ])
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "an integer from 1 to 500"
)]
fn session_log(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    home: &Path,
) -> Replies {
    let id = text(msg, "sessionId");
    let limit = if msg.contains_key("limit") {
        number(msg, "limit")
    } else {
        Some(SESSION_LOG_DEFAULT_LIMIT)
    };
    let valid_limit =
        limit.filter(|l| l.fract() == 0.0 && (1.0..=SESSION_LOG_MAX_LIMIT).contains(l));
    let (Some(id), Some(limit)) = (id.filter(|id| is_session_log_id(id)), valid_limit) else {
        return Err(Failure::new(
            "invalid_session_log_request",
            "Cần có sessionId hợp lệ và limit từ 1 đến 500.",
        ));
    };
    let directory = session_log_directory(folder.store().namespace_dir());
    let board = read_session_log(&OsFs, &directory, id, limit as usize)
        .map_err(|error| Failure::new("company_command_failed", format!("{error:?}")))?;
    // A Claude Code run has no board log of its own: its transcript is the log.
    let entries = if board.is_empty() {
        let root = claude_log::claude_projects_root(home);
        json!(claude_log::read_claude_transcript_log(
            id,
            limit as usize,
            &root
        ))
    } else {
        json!(board)
    };
    Ok(vec![
        json!({ "type": "companySessionLog", "requestId": rid(request_id), "sessionId": id, "replay": true, "entries": entries }),
    ])
}

/// `ompSessionDirectories`: the folder and the board sessions' cwds inside it.
fn omp_dirs(folder: &Folder, env: Env<'_>) -> Vec<std::path::PathBuf> {
    let (coding_agent_dir, config_dir) = (
        std::env::var("PI_CODING_AGENT_DIR").ok(),
        std::env::var("PI_CONFIG_DIR").ok(),
    );
    let omp_env = OmpEnv {
        coding_agent_dir: coding_agent_dir.as_deref(),
        config_dir: config_dir.as_deref(),
    };
    let root = omp_sessions_root(&omp_env, env.home);
    let temp = std::env::temp_dir();
    let mut folders = vec![std::path::PathBuf::from(&folder.path)];
    let state = folder.store().state().clone();
    folders.extend(
        state
            .sessions
            .values()
            .filter_map(|s| s.cwd.clone())
            .map(std::path::PathBuf::from)
            .filter(|cwd| cwd.starts_with(&folder.path)),
    );
    folders
        .iter()
        .map(|f| omp_session_dir_for_folder(&OsFs, f, &root, &temp, env.home))
        .collect()
}

fn omp_sessions(request_id: Option<&str>, folder: &Folder, env: Env<'_>) -> Replies {
    let state = folder.store().state().clone();
    let by_file: std::collections::HashMap<String, String> = state
        .sessions
        .values()
        .filter_map(|s| {
            Some((
                comparable_omp_path(std::path::Path::new(s.native_session_path.as_ref()?)),
                s.id.clone(),
            ))
        })
        .collect();
    let sessions = list_omp_session_files(&OsFs, &omp_dirs(folder, env), &by_file)
        .map_err(|error| Failure::new("company_command_failed", error.to_string()))?;
    Ok(vec![
        json!({ "type": "companyOmpSessions", "requestId": rid(request_id), "folder": folder.path, "sessions": sessions }),
    ])
}

async fn resume(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    let file = text(msg, "file").filter(|f| !f.is_empty());
    let file = file.ok_or_else(|| {
        Failure::new("invalid_session_resume", "Cần có đường dẫn file phiên OMP.")
    })?;
    let resolved = assert_omp_session_file_in(&OsFs, file, &omp_dirs(folder, env))?;
    let id = chat::resume_omp(folder, env.home, env.dist_dir, &resolved).await?;
    Ok(vec![with_session(ok(request_id), &id)])
}

/// Node's `ok(send, requestId, undefined, sessionId)`.
fn with_session(mut reply: Value, session_id: &str) -> Value {
    reply["sessionId"] = json!(session_id);
    reply
}

fn terminal_size(msg: &Map<String, Value>, key: &str, max: f64) -> Option<f64> {
    match msg.get(key) {
        None | Some(Value::Null) => Some(1.0),
        Some(value) => value
            .as_f64()
            .filter(|n| n.fract() == 0.0 && (1.0..=max).contains(n)),
    }
}

fn terminal_attach(msg: &Map<String, Value>, _folder: &Folder) -> Replies {
    let (session, epoch) = (
        text(msg, "sessionId").filter(|s| !s.is_empty()),
        number(msg, "runEpoch"),
    );
    let (Some(session), Some(epoch)) = (session, epoch) else {
        return Err(Failure::new(
            "invalid_terminal_attach",
            "Cần có sessionId và runEpoch.",
        ));
    };
    if terminal_size(msg, "cols", TERMINAL_MAX_COLS).is_none()
        || terminal_size(msg, "rows", TERMINAL_MAX_ROWS).is_none()
    {
        return Err(Failure::new(
            "invalid_terminal_attach",
            "cols và rows phải là số nguyên từ 1 đến 1000 và 500.",
        ));
    }
    // No run is live under the Rust engine yet, so no session has a terminal.
    Err(Failure::new(
        "terminal_session_not_live",
        format!(
            "Session {session} has no live run at epoch {}; its terminal is not available.",
            js_number(epoch)
        ),
    ))
}

async fn prompt_submit(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    let prompt = object(msg, "prompt");
    let body = prompt.and_then(|p| text(p, "text"));
    let delivery = prompt
        .and_then(|p| text(p, "delivery"))
        .filter(|d| PROMPT_DELIVERIES.contains(d));
    let (Some(prompt), Some(body), Some(_)) = (prompt, body, delivery) else {
        return Err(Failure::new(
            "invalid_prompt",
            "Cần có nội dung prompt và cách gửi.",
        ));
    };
    if text(prompt, "mode").is_some_and(|mode| mode != "chat" && mode != "company") {
        return Err(Failure::new(
            "invalid_prompt",
            "Chế độ prompt phải là chat hoặc company.",
        ));
    }
    if body.len() > MAX_PROMPT_BYTES {
        return Err(Failure::new(
            "prompt_too_large",
            format!("Prompt vượt quá {MAX_PROMPT_BYTES} byte."),
        ));
    }
    let answer_id = text(prompt, "requestId").or(request_id);
    let routed = chat::submit(folder, env.dist_dir, prompt, rid(answer_id)).await?;
    let reply = ok(answer_id);
    Ok(vec![match routed {
        Some(id) => with_session(reply, &id),
        None => reply,
    }])
}

async fn contract_decision(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    dist_dir: &Path,
) -> Replies {
    let id = text(msg, "contractId").filter(|id| !id.is_empty());
    let decision = text(msg, "decision").filter(|d| CONTRACT_DECISIONS.contains(d));
    let (Some(id), Some(revision), Some(decision)) = (id, number(msg, "revision"), decision) else {
        return Err(Failure::new(
            "invalid_contract_decision",
            "Cần có id hợp đồng, revision và quyết định.",
        ));
    };
    let note = text(msg, "note");
    coordinator::decide_contract(folder, dist_dir, id, revision, decision, note).await?;
    Ok(vec![ok(request_id)])
}

async fn question_answer(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    let answer = object(msg, "answer")
        .ok_or_else(|| Failure::new("invalid_answer", "Cần có payload trả lời."))?;
    coordinator::answer_question(folder, env.dist_dir, answer).await?;
    // Node answers on the answer's own request id when it has one.
    Ok(vec![ok(text(answer, "requestId").or(request_id))])
}

async fn session_control(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    let id = text(msg, "sessionId").filter(|id| !id.is_empty());
    let action = text(msg, "action").filter(|a| SESSION_ACTIONS.contains(a));
    let (Some(id), Some(epoch), Some(action)) = (id, number(msg, "runEpoch"), action) else {
        return Err(Failure::new(
            "invalid_session_control",
            "Cần có id phiên, run epoch và hành động.",
        ));
    };
    coordinator::control_session(folder, env.home, env.dist_dir, id, action, epoch).await?;
    Ok(vec![ok(request_id)])
}

async fn session_rename(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
) -> Replies {
    let id = text(msg, "sessionId").filter(|id| is_session_log_id(id));
    let name = text(msg, "name").unwrap_or("").trim();
    // JS length counts UTF-16 units.
    let length = name.encode_utf16().count();
    let (Some(id), true) = (id, (1..=SESSION_NAME_MAX).contains(&length)) else {
        return Err(Failure::new(
            "invalid_session_rename",
            format!("Cần có sessionId hợp lệ và tên từ 1 đến {SESSION_NAME_MAX} ký tự."),
        ));
    };
    coordinator::rename(folder, id, name).await?;
    Ok(vec![ok(request_id)])
}

async fn session_info(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
) -> Replies {
    let id = text(msg, "sessionId").filter(|id| is_session_log_id(id));
    let id =
        id.ok_or_else(|| Failure::new("invalid_session_info_request", "Cần có sessionId hợp lệ."))?;
    let info = chat::session_info(folder, id).await?;
    Ok(vec![
        json!({ "type": "companySessionInfo", "requestId": rid(request_id), "sessionId": id, "info": info }),
    ])
}

async fn prompt_cancel(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    let id = text(msg, "promptId").filter(|id| !id.is_empty());
    let id = id.ok_or_else(|| Failure::new("invalid_prompt_cancel", "Cần có id prompt."))?;
    coordinator::cancel_prompt(folder, env.home, id).await?;
    Ok(vec![ok(request_id)])
}

async fn settings_update(
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    folder: &Folder,
    env: Env<'_>,
) -> Replies {
    let profiles = object(msg, "roleProfiles")
        .ok_or_else(|| Failure::new("invalid_settings", "Cần có roleProfiles."))?;
    // `getModelCatalog`: the folder's cached CLI read (the live-run fallback needs a live run,
    // and none runs under this engine yet).
    let catalog = || folder.runs.model_catalog(folder, env.dist_dir);
    coordinator::update_settings(folder, profiles, catalog).await?;
    Ok(vec![ok(request_id)])
}

/// Node's `ok` for commands that reply nothing else.
#[must_use]
pub fn ok_reply(request_id: Option<&str>) -> Value {
    ok(request_id)
}
