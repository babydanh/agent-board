//! Port of `sessionStop.ts`: ends a live ledger session the Project tree lists by killing its
//! process tree, the way closing its terminal would. A subagent shares its parent's process and
//! cannot be stopped alone; the board never stops itself: neither this host's process, any of its
//! ancestors, nor the Node process it started (named by the reverse replica) is ever a target.

use std::collections::HashMap;
use std::time::Duration;

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs};

use crate::ledger::db::SessionRow;
use crate::ledger::process::{RunOptions, run};

use super::error::ProjectError;
use super::ports::NodeReplica;

const ENDED: &str = "Phiên này đã kết thúc.";
const SUBAGENT: &str = "Subagent chạy chung tiến trình với phiên cha: tắt phiên cha để dừng nó.";
const NO_PID: &str = "Sổ hoạt động không ghi tiến trình của phiên này.";
const SELF: &str = "Đây là tiến trình của chính board.";
const DEAD: &str = "Tiến trình của phiên đã dừng.";
const KILL_TIMEOUT: Duration = Duration::from_secs(30);

/// `processAlive`: whether a process with this pid runs; one the OS will not describe counts as
/// running (Node's `EPERM`).
pub(crate) fn process_alive(pid: i64) -> bool {
    let Ok(pid) = u32::try_from(pid) else {
        return false;
    };
    !matches!(NativeOs.probe(pid), ProbeResult::Absent)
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
    pub(crate) is_alive: &'a (dyn Fn(i64) -> bool + Send + Sync),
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
    if !(deps.is_alive)(pid) {
        return Err(ProjectError::user(DEAD));
    }
    Ok(pid)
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
