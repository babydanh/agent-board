//! Ledger rows and herdr panes as tree sessions: which rows show (live, or
//! ended lately), what they are joined to (board session, spawner, herdr pane,
//! edited checkouts and files, transcript facts) and the session nodes they become.

use std::collections::{HashMap, HashSet};

use crate::fleet::snapshot::engine_for_kind;
use crate::ledger::db::SessionRow;
use crate::ledger::text::{format_time, iso_time, parse_time, path_key};
use crate::projects::progress::{TranscriptFacts, is_uuid};
use crate::projects::text::{js_suffix, js_trim};

use super::node::{NodeValue, TreeNode};
use super::repos::map_all;
use super::{AgentReplica, HerdrProjectSession, TreeSource, board_agent_status};

/// How far back a session's latest intent is looked up for its title.
const SESSION_INTENT_WINDOW_MS: i64 = 6 * 60 * 60 * 1000;
/// How long an ended session stays in the tree.
const ENDED_SESSION_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
/// At most this many ended sessions stay, the newest ones.
const ENDED_SESSIONS_MAX: usize = 20;
/// Event kinds that edit a file (`EDIT_KINDS` of projectDiffEngine.ts).
const EDIT_KINDS: [&str; 2] = ["edit", "write"];

/// `TitledSessionRow`: a ledger row with what the tree joined to it.
#[derive(Debug, Clone, Default)]
pub(crate) struct TitledRow {
    pub(crate) row: SessionRow,
    pub(crate) intent: Option<String>,
    pub(crate) board_session_id: Option<String>,
    pub(crate) parent_session_id: Option<String>,
    pub(crate) herdr_pane_id: Option<String>,
    /// The checkouts the session edited lately, newest first.
    pub(crate) edit_checkouts: Option<Vec<String>>,
    /// Path keys of the files the session edited lately.
    pub(crate) edit_files: Option<HashSet<String>>,
    pub(crate) facts: TranscriptFacts,
}

impl From<SessionRow> for TitledRow {
    fn from(row: SessionRow) -> Self {
        Self {
            row,
            ..Self::default()
        }
    }
}

/// `ProjectSessionSnapshot`.
#[derive(Debug, Clone, Default)]
pub(crate) struct SessionSnapshot {
    pub(crate) engine: String,
    pub(crate) agent_kind: String,
    pub(crate) id: String,
    pub(crate) status: String,
    pub(crate) title: String,
    pub(crate) cwd: String,
    pub(crate) board_session_id: Option<String>,
    pub(crate) parent_session_id: Option<String>,
    pub(crate) herdr_pane_id: Option<String>,
    pub(crate) edit_checkouts: Option<Vec<String>>,
    pub(crate) facts: TranscriptFacts,
    pub(crate) stopped_at: Option<String>,
    pub(crate) transcript_id: Option<String>,
}

fn is_sub(row: &SessionRow) -> bool {
    row.agent_kind
        .as_deref()
        .is_some_and(|kind| kind.to_lowercase() == "sub")
}

fn non_empty(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

/// `engineForLedger`.
pub(crate) fn engine_for_ledger(row: &SessionRow) -> &'static str {
    engine_for_kind(row.agent_kind.as_deref()).unwrap_or("omp")
}

fn agent_kind_for_ledger(row: &SessionRow) -> &'static str {
    if is_sub(row) {
        "sub"
    } else {
        engine_for_ledger(row)
    }
}

/// A subagent's task (its transcript's name), else a telling agent name, else the intent, else the short id.
fn title_for_ledger(row: &TitledRow) -> String {
    if is_sub(&row.row)
        && let Some(file) = non_empty(row.row.session_file.as_ref())
    {
        let task = strip_jsonl(file.rsplit(['\\', '/']).next().unwrap_or_default(), true);
        if !task.is_empty() {
            return task.to_owned();
        }
    }
    let name = row.row.agent_name.as_deref().map_or_default(js_trim);
    if !name.is_empty() && name != "main" {
        return name.to_owned();
    }
    row.intent
        .clone()
        .unwrap_or_else(|| format!("…{}", js_suffix(&row.row.session_id, 8)))
}

/// `name.replace(/\.jsonl?$/, '')`, case-blind when asked (the `i` flag).
fn strip_jsonl(name: &str, any_case: bool) -> &str {
    for suffix in [".jsonl", ".json"] {
        let Some(start) = name.len().checked_sub(suffix.len()) else {
            continue;
        };
        let Some(tail) = name.get(start..) else {
            continue;
        };
        if tail == suffix || (any_case && tail.eq_ignore_ascii_case(suffix)) {
            return &name[..start];
        }
    }
    name
}

/// A transcript path compared case- and separator-blind, without its extension.
fn file_stem(file: &str) -> String {
    let folded = file.replace('\\', "/").to_lowercase();
    strip_jsonl(&folded, false).to_owned()
}

/// `endedMainRows`: indexes and exit times of main sessions that ended, leaving out
/// one a herdr pane already lists (by transcript, or by id, a Claude file being named after it).
pub(crate) fn ended_main_rows(
    rows: &[SessionRow],
    panes: &[HerdrProjectSession],
) -> Vec<(usize, i64)> {
    let pane_files: HashSet<String> = panes
        .iter()
        .filter_map(|pane| pane.session_file.as_deref())
        .map(file_stem)
        .collect();
    let mut pane_ids: HashSet<String> = panes
        .iter()
        .filter_map(|pane| pane.session_id.as_deref())
        .map(str::to_lowercase)
        .collect();
    for stem in &pane_files {
        pane_ids.insert(stem.rsplit('/').next().unwrap_or_default().to_owned());
    }
    rows.iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let at = parse_time(row.ended_at.as_deref())?;
            if is_sub(row) || pane_ids.contains(&row.session_id.to_lowercase()) {
                return None;
            }
            let held = non_empty(row.session_file.as_ref())
                .is_some_and(|file| pane_files.contains(&file_stem(file)));
            (!held).then_some((index, at))
        })
        .collect()
}

/// Live rows, plus the newest 20 main sessions that ended within a day.
pub(crate) fn with_recently_ended(
    rows: Vec<SessionRow>,
    panes: &[HerdrProjectSession],
    now: i64,
) -> Vec<SessionRow> {
    let mut ended: Vec<(usize, i64)> = ended_main_rows(&rows, panes)
        .into_iter()
        .filter(|(_, at)| now - at <= ENDED_SESSION_WINDOW_MS)
        .collect();
    ended.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let kept: HashSet<usize> = ended
        .into_iter()
        .take(ENDED_SESSIONS_MAX)
        .map(|(index, _)| index)
        .collect();
    rows.into_iter()
        .enumerate()
        .filter(|(index, row)| row.ended_at.is_none() || kept.contains(index))
        .map(|(_, row)| row)
        .collect()
}

/// A live row whose process is gone ends when it was last seen; one with no time at all is dropped.
pub(crate) fn with_dead_processes_ended(
    rows: Vec<SessionRow>,
    is_alive: impl Fn(i64, &SessionRow) -> Option<bool>,
) -> Vec<SessionRow> {
    rows.into_iter()
        .filter_map(|mut row| {
            let Some(pid) = row.pid.filter(|_| row.ended_at.is_none()) else {
                return Some(row);
            };
            if is_alive(pid, &row) != Some(false) {
                return Some(row);
            }
            let ended = row
                .last_seen
                .clone()
                .or_else(|| row.heartbeat.clone())
                .or_else(|| row.started_at.clone());
            row.ended_at = Some(ended?);
            Some(row)
        })
        .collect()
}

/// `parentSessions`: each live session's spawner, by transcript folder, else the
/// single live main session of its process.
pub(crate) fn parent_sessions(rows: &[SessionRow]) -> HashMap<String, String> {
    let live: Vec<&SessionRow> = rows.iter().filter(|row| row.ended_at.is_none()).collect();
    let stems: Vec<(&str, String)> = live
        .iter()
        .filter_map(|row| {
            non_empty(row.session_file.as_ref())
                .map(|file| (row.session_id.as_str(), format!("{}/", file_stem(file))))
        })
        .collect();
    let mut parents = HashMap::new();
    for row in &live {
        let file = non_empty(row.session_file.as_ref()).map(|file| file_stem(file));
        let mut by_file: Option<&(&str, String)> = None;
        for candidate in stems.iter().filter(|(id, stem)| {
            *id != row.session_id
                && file
                    .as_ref()
                    .is_some_and(|file| file.starts_with(stem.as_str()))
        }) {
            if by_file.is_none_or(|best| candidate.1.len() > best.1.len()) {
                by_file = Some(candidate);
            }
        }
        let parent = match (by_file, row.pid) {
            (Some((id, _)), _) => Some((*id).to_owned()),
            (None, Some(pid)) if is_sub(row) => {
                let mains: Vec<&&SessionRow> = live
                    .iter()
                    .filter(|other| other.pid == Some(pid) && !is_sub(other))
                    .collect();
                (mains.len() == 1).then(|| mains[0].session_id.clone())
            }
            _ => None,
        };
        if let Some(parent) = parent {
            parents.insert(row.session_id.clone(), parent);
        }
    }
    parents
}

#[derive(Default)]
struct EditedBy {
    intents: HashMap<String, String>,
    /// Checkouts in edit order, oldest first (re-editing one moves it last).
    checkouts: HashMap<String, Vec<String>>,
    files: HashMap<String, HashSet<String>>,
}

fn edited_by(source: &dyn TreeSource, now: i64) -> EditedBy {
    let mut edited = EditedBy::default();
    for event in source
        .event_rows(&format_time(now - SESSION_INTENT_WINDOW_MS))
        .iter()
    {
        let intent = event.intent.as_deref().map_or_default(js_trim);
        if !intent.is_empty() {
            edited
                .intents
                .insert(event.session_id.clone(), intent.to_owned());
        }
        if EDIT_KINDS.contains(&event.kind.as_str())
            && let Some(path) = &event.path
        {
            edited
                .files
                .entry(event.session_id.clone())
                .or_default()
                .insert(path_key(path));
        }
        let Some(checkout) = non_empty(event.checkout.as_ref()) else {
            continue;
        };
        let checkouts = edited
            .checkouts
            .entry(event.session_id.clone())
            .or_default();
        checkouts.retain(|known| known != checkout);
        checkouts.push(checkout.clone());
    }
    edited
}

/// `annotateLedgerRows`: latest intent, edited checkouts and files (last hours), board session and spawner.
pub(crate) fn annotate_rows(
    rows: Vec<SessionRow>,
    source: &dyn TreeSource,
    now: i64,
) -> Vec<TitledRow> {
    let edited = edited_by(source, now);
    let parents = parent_sessions(&rows);
    rows.into_iter()
        .map(|row| {
            let id = row.session_id.clone();
            let board_session_id = if row.ended_at.is_none() {
                source.board_session_for(&id)
            } else {
                None
            };
            let edit_checkouts = edited
                .checkouts
                .get(&id)
                .filter(|list| !list.is_empty())
                .map(|list| list.iter().rev().cloned().collect());
            TitledRow {
                intent: edited.intents.get(&id).cloned(),
                board_session_id,
                parent_session_id: parents.get(&id).cloned(),
                edit_checkouts,
                edit_files: edited.files.get(&id).cloned(),
                row,
                ..TitledRow::default()
            }
        })
        .collect()
}

/// `linkHerdrPanes`: a live session takes the pane reporting its transcript (else its id); joined panes are not listed again.
pub(crate) fn link_herdr_panes(
    rows: Vec<TitledRow>,
    panes: Vec<HerdrProjectSession>,
) -> (Vec<TitledRow>, Vec<HerdrProjectSession>) {
    let mut by_file = HashMap::new();
    let mut by_id = HashMap::new();
    for pane in &panes {
        if let Some(file) = &pane.session_file {
            by_file.insert(file_stem(file), pane.id.clone());
        }
        if let Some(id) = &pane.session_id {
            by_id.insert(id.clone(), pane.id.clone());
        }
    }
    let mut joined = HashSet::new();
    let linked = rows
        .into_iter()
        .map(|mut row| {
            if row.row.ended_at.is_some() {
                return row;
            }
            let by_transcript = non_empty(row.row.session_file.as_ref())
                .and_then(|file| by_file.get(&file_stem(file)));
            if let Some(pane) = by_transcript.or_else(|| by_id.get(&row.row.session_id)) {
                joined.insert(pane.clone());
                row.herdr_pane_id = Some(pane.clone());
            }
            row
        })
        .collect();
    (
        linked,
        panes
            .into_iter()
            .filter(|pane| !joined.contains(&pane.id))
            .collect(),
    )
}

/// `withProgress`: rows with what their transcript last wrote (a Claude row without a file is read by its id).
pub(crate) async fn with_progress(rows: Vec<TitledRow>, source: &dyn TreeSource) -> Vec<TitledRow> {
    map_all(rows, |mut row| async move {
        let file = match non_empty(row.row.session_file.as_ref()) {
            Some(file) => file.clone(),
            None if engine_for_ledger(&row.row) == "claude" => row.row.session_id.clone(),
            None => return row,
        };
        if let Some(read) = source.session_facts(&file) {
            row.facts = read.await;
        }
        row
    })
    .await
}

/// `withPaneFacts`: panes no live session joined, with what their transcript says.
pub(crate) async fn with_pane_facts(
    panes: Vec<HerdrProjectSession>,
    source: &dyn TreeSource,
) -> Vec<HerdrProjectSession> {
    map_all(panes, |mut pane| async move {
        let Some(file) = pane.session_file.clone() else {
            return pane;
        };
        if let Some(read) = source.session_facts(&file) {
            pane.facts = read.await;
        }
        pane
    })
    .await
}

fn ledger_status(row: &SessionRow) -> String {
    if row.ended_at.is_some() {
        return "ended".to_owned();
    }
    let state = row.state.as_deref().map_or_default(str::to_lowercase);
    if matches!(state.as_str(), "waiting" | "waiting_input" | "idle") {
        state
    } else {
        "running".to_owned()
    }
}

/// `ledgerSessionSnapshot`: `cwd` is the row's own folder.
pub(crate) fn ledger_session_snapshot(row: &TitledRow, cwd: &str) -> SessionSnapshot {
    SessionSnapshot {
        engine: engine_for_ledger(&row.row).to_owned(),
        agent_kind: agent_kind_for_ledger(&row.row).to_owned(),
        id: row.row.session_id.clone(),
        status: ledger_status(&row.row),
        title: title_for_ledger(row),
        cwd: cwd.to_owned(),
        board_session_id: row.board_session_id.clone(),
        parent_session_id: row.parent_session_id.clone(),
        herdr_pane_id: row.herdr_pane_id.clone(),
        edit_checkouts: row.edit_checkouts.clone(),
        facts: row.facts.clone(),
        stopped_at: parse_time(row.row.ended_at.as_deref()).map(iso_time),
        transcript_id: None,
    }
}

/// `herdrSessionSnapshot`.
pub(crate) fn herdr_session_snapshot(pane: &HerdrProjectSession) -> SessionSnapshot {
    SessionSnapshot {
        engine: "herdr".to_owned(),
        agent_kind: "herdr".to_owned(),
        id: pane.id.clone(),
        status: pane.status.clone(),
        title: pane.title.clone(),
        cwd: pane.cwd.clone(),
        facts: pane.facts.clone(),
        stopped_at: pane.slept_at.clone(),
        transcript_id: pane
            .session_id
            .clone()
            .or_else(|| pane.session_file.as_deref().and_then(transcript_id_of)),
        ..SessionSnapshot::default()
    }
}

/// A board agent as a tree session.
pub(crate) fn board_session_snapshot(agent: &AgentReplica) -> SessionSnapshot {
    SessionSnapshot {
        engine: "board".to_owned(),
        agent_kind: "board".to_owned(),
        id: agent.session_id.clone(),
        status: board_agent_status(agent).to_owned(),
        title: agent
            .agent_name
            .clone()
            .or_else(|| agent.team_name.clone())
            .unwrap_or_default(),
        cwd: agent.project_dir.clone(),
        ..SessionSnapshot::default()
    }
}

/// The uuid a transcript is named after: Claude `<uuid>.jsonl`, omp `<time>_<uuid>.jsonl`.
fn transcript_id_of(file: &str) -> Option<String> {
    let name = file.rsplit(['\\', '/']).next().unwrap_or_default();
    let stem = name
        .len()
        .checked_sub(".jsonl".len())
        .filter(|end| name.is_char_boundary(*end))?;
    if !name[stem..].eq_ignore_ascii_case(".jsonl") {
        return None;
    }
    let start = stem
        .checked_sub(36)
        .filter(|start| name.is_char_boundary(*start))?;
    let id = &name[start..stem];
    let after_separator = start == 0 || name[..start].ends_with('_');
    (after_separator && is_uuid(id)).then(|| id.to_owned())
}

/// `pushSessions`.
pub(crate) fn push_sessions(
    output: &mut Vec<TreeNode>,
    parent_id: &str,
    sessions: Vec<SessionSnapshot>,
) {
    for session in sessions {
        let name = if session.title.is_empty() {
            session.id.clone()
        } else {
            session.title.clone()
        };
        let node = TreeNode::default()
            .with_text("id", format!("{}:{}", session.agent_kind, session.id))
            .with_text("parentId", parent_id)
            .with_text("kind", "session")
            .with_text("name", name)
            .with_text("engine", session.engine)
            .with_text("agentKind", session.agent_kind)
            .with_text("sessionId", session.id)
            .with_text("state", session.status)
            .with_text("title", session.title)
            .with_text("path", session.cwd)
            .with_some("boardSessionId", session.board_session_id.as_ref())
            .with_some("parentSessionId", session.parent_session_id.as_ref())
            .with_some("herdrPaneId", session.herdr_pane_id.as_ref());
        let node = match session.edit_checkouts {
            Some(checkouts) => node.with("editCheckouts", NodeValue::Texts(checkouts)),
            None => node,
        };
        output.push(
            node.with_facts(&session.facts)
                .with_some("stoppedAt", session.stopped_at.as_ref())
                .with_some("transcriptId", session.transcript_id.as_ref()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_id_should_come_from_a_claude_or_omp_file_name_only() {
        let id = "01a17c64-05ec-7096-9639-6d082d87aec8";
        assert_eq!(
            transcript_id_of(&format!("C:/s/2026-10-27T08_{id}.jsonl")).as_deref(),
            Some(id)
        );
        assert_eq!(
            transcript_id_of(&format!(r"C:\s\{id}.JSONL")).as_deref(),
            Some(id)
        );
        assert_eq!(transcript_id_of(&format!("C:/s/x{id}.jsonl")), None);
        assert_eq!(transcript_id_of("C:/s/a.jsonl"), None);
    }

    #[test]
    fn title_should_prefer_a_subagent_task_then_a_name_then_the_intent_then_the_short_id() {
        let sub = TitledRow::from(SessionRow {
            agent_kind: Some("sub".to_owned()),
            session_file: Some(r"C:\s\a\ScoutWebAppUi.JSONL".to_owned()),
            ..SessionRow::default()
        });
        assert_eq!(title_for_ledger(&sub), "ScoutWebAppUi");
        let main = TitledRow::from(SessionRow {
            session_id: "session-12345678".to_owned(),
            agent_name: Some(" main ".to_owned()),
            ..SessionRow::default()
        });
        assert_eq!(title_for_ledger(&main), "…12345678");
        let busy = TitledRow {
            intent: Some("Sửa".to_owned()),
            ..main
        };
        assert_eq!(title_for_ledger(&busy), "Sửa");
    }
}
