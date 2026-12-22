//! Port of `sessionWake.ts`: reopens a main session that exited lately, where it ran. An omp session
//! a board chat ran reopens as that board chat, so one transcript never gets two processes; any
//! other omp or Claude Code session resumes in a new herdr tab (omp from its file, Claude Code from
//! its id). A session already reopened under the same herdr agent name is that wake asked twice.

use serde_json::{Map, Value, json};

use crate::ledger::db::SessionRow;

use super::error::ProjectError;
use super::runner::SessionPorts;
use super::text::js_suffix;
use super::tree::engine_for_ledger;

/// `wakeEndedSession`: where the session runs now (`{paneId}` or `{boardSessionId, folder}`).
pub(crate) async fn wake_session(
    session_id: &str,
    prompt: &str,
    rows: &[SessionRow],
    ports: &dyn SessionPorts,
    is_directory: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<Map<String, Value>, ProjectError> {
    let row = rows
        .iter()
        .find(|row| row.session_id == session_id)
        .ok_or_else(|| ProjectError::user("Sổ hoạt động không còn ghi phiên này."))?;
    if row.ended_at.is_none() {
        return Err(ProjectError::user("Phiên này vẫn đang chạy."));
    }
    if row
        .agent_kind
        .as_deref()
        .is_some_and(|kind| kind.to_lowercase() == "sub")
    {
        return Err(ProjectError::user(
            "Subagent không mở lại riêng được: hãy mở lại phiên cha.",
        ));
    }
    let engine = engine_for_ledger(row);
    if engine != "omp" && engine != "claude" {
        return Err(ProjectError::user(
            "Board chỉ mở lại được phiên omp và Claude.",
        ));
    }
    let cwd = row
        .cwd
        .as_deref()
        .filter(|cwd| !cwd.is_empty() && is_directory(cwd))
        .ok_or_else(|| ProjectError::user("Thư mục của phiên không còn nữa."))?;
    if engine == "omp"
        && let Some(board) = ports.reopen_board_chat(session_id, cwd, prompt).await?
    {
        let mut target = Map::new();
        target.insert("boardSessionId".to_owned(), json!(board.session_id));
        target.insert("folder".to_owned(), json!(board.folder));
        return Ok(target);
    }
    // omp finds the session exactly by its file; Claude Code by its id.
    let resume = match row.session_file.as_deref() {
        Some(file) if engine == "omp" && !file.is_empty() => file,
        _ => session_id,
    };
    // The id's last characters: an omp id starts with its time, so two sessions of one minute share the first ones.
    let compact: String = session_id
        .to_lowercase()
        .chars()
        .filter(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
        .collect();
    let name = format!("{engine}-{}", js_suffix(&compact, 8));
    let pane_id = match ports.find_agent(&name) {
        Some(running) => running.pane_id,
        None => start(ports, cwd, engine, &name, resume, prompt).await?,
    };
    let mut target = Map::new();
    target.insert("paneId".to_owned(), json!(pane_id));
    Ok(target)
}

/// A new herdr tab resuming the session (`createProjectSessionRuntime.startAgent`).
async fn start(
    ports: &dyn SessionPorts,
    cwd: &str,
    engine: &str,
    name: &str,
    resume: &str,
    prompt: &str,
) -> Result<String, ProjectError> {
    let mut input = Map::new();
    input.insert("cwd".to_owned(), json!(cwd));
    input.insert("kind".to_owned(), json!(engine));
    input.insert("name".to_owned(), json!(name));
    input.insert("args".to_owned(), json!(["--resume", resume]));
    let text = super::text::js_trim(prompt);
    if !text.is_empty() {
        input.insert("prompt".to_owned(), json!(text));
    }
    ports
        .start_agent(Value::Object(input))
        .await
        .map_err(ProjectError::Plain)
}
