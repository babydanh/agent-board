//! Port of `server/src/projects/stoppedSessions.ts`: every session that stopped
//! (exited, killed, or put to sleep in herdr), newest first, one cursor page at a
//! time. The cursor is the last item's stop time and key (`<ms>|<key>`), not an
//! offset, so a session that stops between two pages never shifts the next one.

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::ledger::db::SessionRow;
use crate::ledger::text::{now_ms, parse_iso};

use super::error::ProjectError;
use super::paths::js_cmp;
use super::text::js_trim;
use super::tree::{
    HerdrProjectSession, TreeNode, TreeSource, annotate_rows, ended_main_rows, engine_for_ledger,
    herdr_session_snapshot, ledger_session_snapshot, push_sessions, with_dead_processes_ended,
    with_pane_facts, with_progress,
};

const DEFAULT_PAGE_SIZE: f64 = 30.0;
const MAX_PAGE_SIZE: f64 = 100.0;
const BAD_CURSOR: &str = "Con trỏ trang không hợp lệ.";

/// `StoppedListRequest`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoppedListRequest {
    pub(crate) cursor: Option<String>,
    pub(crate) limit: Option<f64>,
    /// Case-insensitive text looked for in the folder, agent name, session id, transcript name and pane title.
    pub(crate) query: Option<String>,
}

/// `StoppedPage`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoppedPage {
    pub(crate) items: Vec<TreeNode>,
    /// Absent on the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) next_cursor: Option<String>,
    /// How many sessions match the query, over all pages.
    pub(crate) total: usize,
}

#[derive(Clone, Copy)]
enum Stopped {
    Row(usize),
    Pane(usize),
}

struct StoppedEntry {
    /// The node id the entry becomes: stable and unique, so it orders ties and anchors the cursor.
    key: String,
    at: i64,
    haystack: String,
    source: Stopped,
}

fn base_name(file: Option<&String>) -> &str {
    file.map_or("", |file| {
        file.rsplit(['\\', '/']).next().unwrap_or_default()
    })
}

fn haystack(parts: &[&str]) -> String {
    parts.join("\n").to_lowercase()
}

fn stopped_entries(rows: &[SessionRow], panes: &[HerdrProjectSession]) -> Vec<StoppedEntry> {
    let ended = ended_main_rows(rows, panes)
        .into_iter()
        .filter_map(|(index, at)| {
            let row = &rows[index];
            let cwd = row.cwd.as_deref().filter(|cwd| !cwd.is_empty())?;
            let name = row.agent_name.as_deref().unwrap_or_default();
            Some(StoppedEntry {
                key: format!("{}:{}", engine_for_ledger(row), row.session_id),
                at,
                haystack: haystack(&[
                    cwd,
                    name,
                    &row.session_id,
                    base_name(row.session_file.as_ref()),
                ]),
                source: Stopped::Row(index),
            })
        });
    let asleep = panes.iter().enumerate().filter_map(|(index, pane)| {
        let at = parse_iso(pane.slept_at.as_deref()?)?;
        let session_id = pane.session_id.as_deref().unwrap_or_default();
        Some(StoppedEntry {
            key: format!("herdr:{}", pane.id),
            at,
            haystack: haystack(&[
                &pane.cwd,
                &pane.title,
                &pane.id,
                session_id,
                base_name(pane.session_file.as_ref()),
            ]),
            source: Stopped::Pane(index),
        })
    });
    let mut entries: Vec<StoppedEntry> = ended.chain(asleep).collect();
    entries.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| js_cmp(&b.key, &a.key)));
    entries
}

/// `/^(\d+)\|(.+)$/`: the stop time (as JavaScript's `Number` reads it) and key.
fn parse_cursor(cursor: &str) -> Result<(f64, &str), ProjectError> {
    let refused = || ProjectError::user(BAD_CURSOR);
    let (at, key) = cursor.split_once('|').ok_or_else(refused)?;
    let digits = !at.is_empty() && at.bytes().all(|byte| byte.is_ascii_digit());
    let line_break = key.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    if !digits || key.is_empty() || line_break {
        return Err(refused());
    }
    Ok((at.parse().map_err(|_| refused())?, key))
}

/// `Math.min(Math.max(Math.trunc(limit ?? 30), 1), 100)` as a `slice` length (NaN slices nothing).
fn page_size(limit: Option<f64>) -> usize {
    let limit = limit.unwrap_or(DEFAULT_PAGE_SIZE).trunc();
    if limit.is_nan() {
        return 0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 1..=100"
    )]
    let size = limit.clamp(1.0, MAX_PAGE_SIZE) as usize;
    size
}

#[expect(
    clippy::cast_precision_loss,
    reason = "ledger times are far below 2^53"
)]
fn is_after(entry: &StoppedEntry, at: f64, key: &str) -> bool {
    match (entry.at as f64).total_cmp(&at) {
        Ordering::Less => true,
        Ordering::Equal => js_cmp(&entry.key, key) == Ordering::Less,
        Ordering::Greater => false,
    }
}

/// One page of stopped sessions, newest first; `cursor` is a previous page's `nextCursor`.
pub(crate) async fn list_stopped_sessions(
    source: &dyn TreeSource,
    herdr: &[HerdrProjectSession],
    request: &StoppedListRequest,
) -> Result<StoppedPage, ProjectError> {
    let limit = page_size(request.limit);
    let needle = request
        .query
        .as_deref()
        .map_or_default(|query| js_trim(query).to_lowercase());
    let rows =
        with_dead_processes_ended(source.session_rows(), |pid, row| source.is_alive(pid, row));
    let matches: Vec<StoppedEntry> = stopped_entries(&rows, herdr)
        .into_iter()
        .filter(|entry| needle.is_empty() || entry.haystack.contains(&needle))
        .collect();
    let total = matches.len();
    let after: Vec<&StoppedEntry> = match request
        .cursor
        .as_deref()
        .filter(|cursor| !cursor.is_empty())
    {
        Some(cursor) => {
            let (at, key) = parse_cursor(cursor)?;
            matches
                .iter()
                .filter(|entry| is_after(entry, at, key))
                .collect()
        }
        None => matches.iter().collect(),
    };
    let page: Vec<&StoppedEntry> = after.iter().take(limit).copied().collect();
    let next_cursor = match page.last() {
        Some(last) if after.len() > limit => Some(format!("{}|{}", last.at, last.key)),
        _ => None,
    };
    Ok(StoppedPage {
        items: page_items(source, &rows, herdr, &page).await,
        next_cursor,
        total,
    })
}

/// The page's session nodes; transcript facts are read for this page only.
async fn page_items(
    source: &dyn TreeSource,
    rows: &[SessionRow],
    herdr: &[HerdrProjectSession],
    page: &[&StoppedEntry],
) -> Vec<TreeNode> {
    let page_rows = page.iter().filter_map(|entry| match entry.source {
        Stopped::Row(index) => Some(rows[index].clone()),
        Stopped::Pane(_) => None,
    });
    let page_panes = page.iter().filter_map(|entry| match entry.source {
        Stopped::Pane(index) => Some(herdr[index].clone()),
        Stopped::Row(_) => None,
    });
    let rows = with_progress(annotate_rows(page_rows.collect(), source, now_ms()), source).await;
    let panes = with_pane_facts(page_panes.collect(), source).await;
    let mut snapshots = HashMap::new();
    for row in &rows {
        let key = format!("{}:{}", engine_for_ledger(&row.row), row.row.session_id);
        snapshots.insert(
            key,
            ledger_session_snapshot(row, row.row.cwd.as_deref().unwrap_or_default()),
        );
    }
    for pane in &panes {
        snapshots.insert(format!("herdr:{}", pane.id), herdr_session_snapshot(pane));
    }
    let mut items = Vec::new();
    for entry in page {
        if let Some(snapshot) = snapshots.remove(&entry.key) {
            let parent = snapshot.cwd.clone();
            push_sessions(&mut items, &parent, vec![snapshot]);
        }
    }
    items
}
