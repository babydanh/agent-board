//! Port of `server/src/projects/projectTree.ts`: the Project tree (Projects,
//! groups, folders, repos, checkouts, changed files, sessions) built from the
//! project store, the activity ledger, git and herdr's panes.
//!
//! Scope: the caches it keeps (repo lists 60 s, change counts 20 s, linked
//! worktree mains for good) live in one `TreeCaches` per host process, a field of
//! the slice's state, never statics. Everything the build reads from outside
//! (ledger rows, git, repo scans, overlap scans, process liveness, board
//! sessions, transcript facts) comes through `TreeSource`.

mod build;
mod node;
mod repos;
mod rows;

use std::future::Future;
use std::pin::Pin;

use pa_protocol::messages::LedgerOverlapScan;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::ledger::db::{EventRow, PendingRow, SessionRow};
use crate::ledger::git::RepoScan;
use crate::ledger::process::{RunOptions, RunResult};

use super::progress::TranscriptFacts;

pub(crate) use build::build_tree;
pub(crate) use node::{TreeNode, TreeSnapshot};
pub(crate) use repos::TreeCaches;
#[cfg_attr(not(test), allow(unused_imports, reason = "used by the tree tests"))]
pub(crate) use rows::parent_sessions;
pub(crate) use rows::{
    TitledRow, annotate_rows, ended_main_rows, engine_for_ledger, herdr_session_snapshot,
    ledger_session_snapshot, link_herdr_panes, push_sessions, with_dead_processes_ended,
    with_pane_facts, with_progress, with_recently_ended,
};

/// A boxed future borrowing its source.
pub(crate) type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What the tree reads from outside the store (`ProjectTreeOptions`).
pub(crate) trait TreeSource: Send + Sync {
    /// The ledger's sessions; none when the ledger cannot be read.
    fn session_rows(&self) -> Vec<SessionRow>;
    /// The ledger's events at or after `since` (a ledger time), oldest first.
    fn event_rows(&self, since: &str) -> Vec<EventRow>;
    fn pending_rows(&self) -> Vec<PendingRow>;
    /// Runs git in `cwd` through the bounded process runner.
    fn git<'a>(
        &'a self,
        cwd: &'a str,
        args: &'a [&'a str],
        options: &'a RunOptions<'a>,
    ) -> Fut<'a, RunResult>;
    /// The repo's checkouts (the ledger passes its cached scans).
    fn read_repo<'a>(&'a self, repo: &'a str) -> Fut<'a, RepoScan>;
    /// The repos under a folder; `None` scans the disk (reused for a minute).
    fn list_repos<'a>(&'a self, _folder: &'a str) -> Option<Fut<'a, Vec<String>>> {
        None
    }
    fn overlap_scans(&self) -> Fut<'_, Vec<LedgerOverlapScan>> {
        Box::pin(async { Vec::new() })
    }
    /// Whether a ledger session's process still runs; `None` keeps the row as it is.
    fn is_alive(&self, _pid: i64, _row: &SessionRow) -> Option<bool> {
        None
    }
    /// The board session an open folder runs for an omp (native) session id.
    fn board_session_for(&self, _native_session_id: &str) -> Option<String> {
        None
    }
    /// What a transcript (a file, or a Claude session id) says; `None` leaves rows without facts.
    fn session_facts<'a>(&'a self, _file: &'a str) -> Option<Fut<'a, TranscriptFacts>> {
        None
    }
}

/// What one build is asked for, besides the store and the source.
#[derive(Debug, Clone, Default)]
pub(crate) struct TreeRequest {
    pub(crate) agents: Vec<AgentReplica>,
    pub(crate) herdr_sessions: Vec<HerdrProjectSession>,
    /// Folders and their sessions only, no git: answers at once while the full tree builds.
    pub(crate) sessions_only: bool,
}

/// The fields of a board agent (`AgentState`) the tree reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct AgentReplica {
    pub(crate) session_id: String,
    pub(crate) project_dir: String,
    pub(crate) is_waiting: bool,
    pub(crate) permission_sent: bool,
    /// The names of the tools running now (`AgentState.activeToolNames`' values).
    #[serde(deserialize_with = "tool_names")]
    pub(crate) active_tool_names: Vec<String>,
    pub(crate) agent_name: Option<String>,
    pub(crate) team_name: Option<String>,
}

/// A list of names, or a tool-id-to-name object as a JS `Map` is often sent.
fn tool_names<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let names = match Value::deserialize(deserializer)? {
        Value::Array(items) => items,
        Value::Object(entries) => entries.into_iter().map(|(_, name)| name).collect(),
        _ => Vec::new(),
    };
    Ok(names
        .into_iter()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect())
}

/// What a Claude agent tracked by hooks shows: a permission prompt or a question waits on the user, else rest or work.
pub(crate) fn board_agent_status(agent: &AgentReplica) -> &'static str {
    if agent.permission_sent {
        return "permission";
    }
    if agent
        .active_tool_names
        .iter()
        .any(|name| name == "AskUserQuestion")
    {
        return "waiting_input";
    }
    if agent.is_waiting {
        "waiting"
    } else {
        "running"
    }
}

/// A herdr pane; its transcript facts are filled in while the tree is built.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HerdrProjectSession {
    pub(crate) id: String,
    pub(crate) cwd: String,
    pub(crate) status: String,
    pub(crate) title: String,
    /// The agent's transcript, when it reported one to herdr; joins the pane to its ledger session.
    pub(crate) session_file: Option<String>,
    /// The agent's session id, when it reported an id instead.
    pub(crate) session_id: Option<String>,
    /// When a sleeping pane was put to sleep (ISO).
    pub(crate) slept_at: Option<String>,
    pub(crate) facts: TranscriptFacts,
}

/// herdr's panes (working, then sleeping) as Project tree sessions; a pane with no cwd is left out.
pub(crate) fn herdr_project_sessions(snapshot: Option<&Value>) -> Vec<HerdrProjectSession> {
    let Some(snapshot) = snapshot else {
        return Vec::new();
    };
    ["agents", "sleeping"]
        .into_iter()
        .filter_map(|key| snapshot.get(key).and_then(Value::as_array))
        .flatten()
        .filter_map(herdr_pane)
        .collect()
}

fn herdr_pane(pane: &Value) -> Option<HerdrProjectSession> {
    let text = |key: &str| pane.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(HerdrProjectSession {
        cwd: text("cwd")?,
        id: text("paneId").unwrap_or_default(),
        status: text("status").unwrap_or_else(|| "sleeping".to_owned()),
        title: text("title").or_else(|| text("name")).unwrap_or_default(),
        session_file: text("sessionFile"),
        session_id: text("sessionId"),
        slept_at: text("sleptAt"),
        facts: TranscriptFacts::default(),
    })
}
