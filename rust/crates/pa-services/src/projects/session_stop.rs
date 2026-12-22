//! Port of `sessionStop.ts`: ends a live ledger session the Project tree lists by killing its
//! process tree, the way closing its terminal would. A subagent shares its parent's process and
//! cannot be stopped alone; the board never stops itself: neither this host's process, any of its
//! ancestors, nor the Node process it started (named by the reverse replica) is ever a target.
//!
//! The OS gives the pid of a process that ended to a new one, and the ledger keeps no start time.
//! What it does keep is when the session last wrote to it, from its own process: a process that
//! started after that is not the session's.

use std::collections::HashMap;
use std::time::Duration;

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessIdentity, ProcessOs};

use crate::ledger::db::SessionRow;
use crate::ledger::process::{RunOptions, run};
use crate::ledger::text::parse_time;

use super::error::ProjectError;
use super::ports::NodeReplica;

const ENDED: &str = "Phiên này đã kết thúc.";
const SUBAGENT: &str = "Subagent chạy chung tiến trình với phiên cha: tắt phiên cha để dừng nó.";
const NO_PID: &str = "Sổ hoạt động không ghi tiến trình của phiên này.";
const SELF: &str = "Đây là tiến trình của chính board.";
const DEAD: &str = "Tiến trình của phiên đã dừng.";
const RECYCLED: &str =
    "Tiến trình của phiên đã dừng: mã tiến trình của nó nay thuộc chương trình khác.";
const UNPROVEN: &str =
    "Không xác minh được tiến trình này có phải của phiên hay không nên không dừng.";
/// The ledger's text drops the milliseconds of a time.
const LEDGER_TIME_RESOLUTION_MS: u64 = 1_000;
const KILL_TIMEOUT: Duration = Duration::from_secs(30);

/// What the OS says about `pid` right now.
pub(crate) fn probe(pid: i64) -> ProbeResult {
    u32::try_from(pid).map_or(ProbeResult::Absent, |pid| NativeOs.probe(pid))
}

/// `startedWithinSession`: whether `identity` can be the session's process; `None` when either side
/// has no time to compare. A resumed session writes its new pid and the time together, so it can.
fn started_within_session(identity: &ProcessIdentity, row: &SessionRow) -> Option<bool> {
    let start = i64::try_from(identity.start_time_ms?).ok()?;
    let recorded = [&row.last_seen, &row.heartbeat, &row.started_at]
        .into_iter()
        .filter_map(|text| parse_time(text.as_deref()))
        .max()?;
    let slack = LEDGER_TIME_RESOLUTION_MS + identity.start_time_source.tolerance_ms();
    Some(start <= recorded.saturating_add_unsigned(slack))
}

/// `ownsSession`: whether the process is the session's, for a stop. agy's hook keeps the pid it knew
/// for as long as any process holds it, and writes it with a new time: there the image has to be
/// agy's as well.
fn owns_session(identity: &ProcessIdentity, row: &SessionRow) -> Option<bool> {
    let image = identity.image_name.rsplit(['/', '\\']).next()?;
    let is_agy = |name: &str| name.eq_ignore_ascii_case("agy");
    if row.agent_kind.as_deref().is_some_and(is_agy)
        && !is_agy(image)
        && !image.eq_ignore_ascii_case("agy.exe")
    {
        return Some(false);
    }
    started_within_session(identity, row)
}

/// Whether the session's process still runs, for display: one the OS will not describe, or without
/// a time to compare, counts as running (Node's `EPERM` and `currentSessionRows`).
pub(crate) fn session_alive(found: &ProbeResult, row: &SessionRow) -> bool {
    match found {
        ProbeResult::Absent => false,
        ProbeResult::Unknown(_) => true,
        ProbeResult::Running(identity) => started_within_session(identity, row) != Some(false),
    }
}

/// This process and every ancestor the OS names, nearest first.
pub(crate) fn own_lineage() -> Vec<i64> {
    let mut lineage = vec![i64::from(std::process::id())];
    let Ok(links) = NativeOs.parent_links() else {
        return lineage;
    };
    let parents: HashMap<u32, u32> = links
        .iter()
        .map(|link| (link.pid, link.parent_pid))
        .collect();
    let mut current = std::process::id();
    while let Some(parent) = parents.get(&current).copied() {
        if parent == 0 || lineage.contains(&i64::from(parent)) {
            break;
        }
        lineage.push(i64::from(parent));
        current = parent;
    }
    lineage
}

/// The pids a stop never kills: this host, its ancestors and the Node child the replica names.
pub(crate) fn protected_pids(replica: &NodeReplica) -> Vec<i64> {
    let mut protected = own_lineage();
    protected.extend(replica.node_pid.filter(|pid| *pid > 0));
    protected
}

/// What a stop checks and kills; the real OS in production, fakes in the tests.
pub(crate) struct StopDeps<'a> {
    /// Which process holds a pid right now, and since when.
    pub(crate) probe: &'a (dyn Fn(i64) -> ProbeResult + Send + Sync),
    /// Pids never stopped: the host's own, its ancestors' and Node's.
    pub(crate) protected: &'a [i64],
}

/// `stopLedgerSession` up to the kill: the pid to end.
pub(crate) fn pid_to_stop(
    session_id: &str,
    rows: &[SessionRow],
    deps: &StopDeps<'_>,
) -> Result<i64, ProjectError> {
    let row = rows
        .iter()
        .find(|row| row.session_id == session_id)
        .filter(|row| row.ended_at.is_none())
        .ok_or_else(|| ProjectError::user(ENDED))?;
    if row
        .agent_kind
        .as_deref()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("sub"))
    {
        return Err(ProjectError::user(SUBAGENT));
    }
    let pid = row
        .pid
        .filter(|pid| *pid > 0)
        .ok_or_else(|| ProjectError::user(NO_PID))?;
    if deps.protected.contains(&pid) {
        return Err(ProjectError::user(SELF));
    }
    // Read last, right before the kill: the pid may have changed hands since the tree was drawn.
    let own = match (deps.probe)(pid) {
        ProbeResult::Absent => return Err(ProjectError::user(DEAD)),
        ProbeResult::Unknown(_) => None,
        ProbeResult::Running(identity) => owns_session(&identity, row),
    };
    match own {
        Some(true) => Ok(pid),
        Some(false) => Err(ProjectError::user(RECYCLED)),
        None => Err(ProjectError::user(UNPROVEN)),
    }
}

/// `killClaudeTree`: the process and the ones it started. Windows: `taskkill /PID <pid> /T /F`
/// by its system path; elsewhere SIGTERM to the process group, then to the pid. Runs in the
/// background, as Node's `execFile` with an ignored callback does.
pub(crate) fn kill_tree(pid: i64) {
    if pid <= 0 {
        return;
    }
    tokio::spawn(async move {
        let options = RunOptions {
            cwd: None,
            timeout: KILL_TIMEOUT,
            ok_codes: &[0],
            max_bytes: 64 * 1024,
            env: &[],
        };
        for argv in kill_commands(pid) {
            let (program, args) = argv.split_at(1);
            if run(program, args, &options).await.ok {
                break;
            }
        }
    });
}

#[cfg(windows)]
fn kill_commands(pid: i64) -> Vec<Vec<String>> {
    let program = pa_os::system::system_program("taskkill.exe")
        .to_string_lossy()
        .into_owned();
    vec![vec![
        program,
        "/PID".to_owned(),
        pid.to_string(),
        "/T".to_owned(),
        "/F".to_owned(),
    ]]
}

#[cfg(not(windows))]
fn kill_commands(pid: i64) -> Vec<Vec<String>> {
    let program = pa_os::system::system_program("kill")
        .to_string_lossy()
        .into_owned();
    let kill = |target: String| vec![program.clone(), "-TERM".to_owned(), "--".to_owned(), target];
    vec![kill(format!("-{pid}")), kill(pid.to_string())]
}
