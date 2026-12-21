//! The commands Node's follower answers from the folder's own disk (`openFollowerCompanyHost`,
//! `workspaceCompanyHost.ts` 1316-1371: its services keep `store` and `workspaceRoot`): the file
//! list and reads, artifacts, attachment uploads and the session log. They run the checks and
//! the reads of [`crate::company::core`] for an owned folder, on a store that is never loaded
//! (a follower reads artifacts and logs, never the state the owner writes).
//!
//! Scope: stateless; one call per command, on one followed folder.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use pa_domain::company::session_log::{is_session_log_id, read_session_log, session_log_directory};
use serde_json::{Map, Value, json};
use sha2::Digest as _;

use crate::company::error::Failure;
use crate::company::fields::{number, text};
use crate::company::folder::Store;
use crate::company::os_fs::OsFs;
use crate::company::{claude_log, files};
use crate::ingress::FALLBACK_REQUEST_ID;

const ARTIFACT_PAGE_BYTES: f64 = 64.0 * 1024.0;
const ATTACHMENT_MAX_BYTES: usize = 6 * 1024 * 1024;
const SESSION_LOG_DEFAULT_LIMIT: f64 = 200.0;
const SESSION_LOG_MAX_LIMIT: f64 = 500.0;

/// The followed folder on this board's disk.
pub struct Disk<'a> {
    /// The canonical folder path (`workspaceRoot`).
    pub root: &'a str,
    /// Its store, never loaded.
    pub store: &'a Mutex<Store>,
    /// Where Claude Code keeps its transcripts; `None`: no fallback.
    pub home: Option<&'a Path>,
}

type Replies = Result<Vec<Value>, Failure>;

fn rid(request_id: Option<&str>) -> &str {
    request_id.unwrap_or(FALLBACK_REQUEST_ID)
}

fn invalid_path() -> Failure {
    Failure::new(
        "invalid_path",
        "Cần có đường dẫn tương đối so với workspace.",
    )
}

/// Runs one disk command.
///
/// # Errors
/// The `companyCommandResult` failure Node would send.
pub fn run(
    kind: &str,
    msg: &Map<String, Value>,
    request_id: Option<&str>,
    disk: &Disk<'_>,
) -> Replies {
    match kind {
        "companyFileListRequest" => {
            let requested = text(msg, "path").ok_or_else(invalid_path)?;
            let entries = files::list(disk.root, requested)?;
            Ok(vec![
                json!({ "type": "companyFileList", "requestId": rid(request_id), "path": requested, "entries": entries }),
            ])
        }
        "companyFileReadRequest" => {
            let requested = text(msg, "path").ok_or_else(invalid_path)?;
            let offset = number(msg, "offset").unwrap_or(0.0);
            let limit = number(msg, "limit").unwrap_or(64.0 * 1024.0);
            let content = files::read(disk.root, requested, offset, limit)?;
            Ok(vec![
                json!({ "type": "companyFileRead", "requestId": rid(request_id), "content": content }),
            ])
        }
        "companyArtifactRequest" => artifact(msg, request_id, disk),
        "companyAttachmentUpload" => attachment(msg, request_id, disk),
        _ => session_log(msg, request_id, disk),
    }
}

fn store<'a>(disk: &Disk<'a>) -> std::sync::MutexGuard<'a, Store> {
    disk.store.lock().unwrap_or_else(PoisonError::into_inner)
}

fn artifact(msg: &Map<String, Value>, request_id: Option<&str>, disk: &Disk<'_>) -> Replies {
    let id = text(msg, "artifactId").filter(|id| !id.is_empty());
    let offset = number(msg, "offset").unwrap_or(0.0);
    let limit = number(msg, "limit")
        .unwrap_or(ARTIFACT_PAGE_BYTES)
        .min(ARTIFACT_PAGE_BYTES);
    let id = id.ok_or_else(|| Failure::new("invalid_artifact_id", "Cần có artifactId."))?;
    let page = store(disk).read_artifact(id, offset, limit)?;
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

fn attachment(msg: &Map<String, Value>, request_id: Option<&str>, disk: &Disk<'_>) -> Replies {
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
    let artifact_id = store(disk).write_artifact(&bytes, media)?;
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
fn session_log(msg: &Map<String, Value>, request_id: Option<&str>, disk: &Disk<'_>) -> Replies {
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
    let directory = session_log_directory(store(disk).namespace_dir());
    let board = read_session_log(&OsFs, &directory, id, limit as usize)
        .map_err(|error| Failure::new("company_command_failed", format!("{error:?}")))?;
    // A Claude Code run has no board log of its own: its transcript is the log.
    let entries = match disk.home {
        Some(home) if board.is_empty() => {
            let root = claude_log::claude_projects_root(home);
            json!(claude_log::read_claude_transcript_log(
                id,
                limit as usize,
                &root
            ))
        }
        _ => json!(board),
    };
    Ok(vec![
        json!({ "type": "companySessionLog", "requestId": rid(request_id), "sessionId": id, "replay": true, "entries": entries }),
    ])
}
