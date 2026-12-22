//! herdr replies the roster is built from, and the git facts added to it
//! (the parse and decorate helpers of `herdrLink.ts`).

use std::collections::HashMap;
use std::time::Duration;

use pa_protocol::messages::{HerdrAgent, HerdrAgentStatus, HerdrSleepingSession};
use serde_json::Value;
use tokio::process::Command;

use super::error::{AGENT_NOT_FOUND_MESSAGE, Code, HerdrError};
use super::json::{field, non_empty_field, str_field};
use super::node_path::{Style, basename, dirname, resolve};
use super::sleep::{PaneFact, SleepingSession};

const GIT_TIMEOUT: Duration = Duration::from_secs(5);
/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Git facts for the checkout a cwd sits in; `branch` is absent on a detached HEAD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitCheckout {
    pub(crate) repo: Option<String>,
    pub(crate) branch: Option<String>,
    pub(crate) worktree_root: String,
}

/// `agent.list` entries, sorted by pane id; an entry without pane or workspace id is skipped.
pub(crate) fn parse_agent_list(result: &Value) -> Result<Vec<HerdrAgent>, HerdrError> {
    let list = field(result, "agents")
        .and_then(Value::as_array)
        .ok_or_else(HerdrError::invalid_reply)?;
    let mut agents: Vec<HerdrAgent> = list.iter().filter_map(to_herdr_agent).collect();
    agents.sort_by(|a, b| a.pane_id.cmp(&b.pane_id));
    Ok(agents)
}

fn to_herdr_agent(info: &Value) -> Option<HerdrAgent> {
    let pane_id = str_field(info, "pane_id")?;
    let workspace_id = str_field(info, "workspace_id")?;
    let status = match str_field(info, "agent_status") {
        Some("working") => HerdrAgentStatus::Working,
        Some("blocked") => HerdrAgentStatus::Blocked,
        Some("idle") => HerdrAgentStatus::Idle,
        Some("done") => HerdrAgentStatus::Done,
        _ => HerdrAgentStatus::Unknown,
    };
    let session = field(info, "agent_session");
    let session_value = session.and_then(|session| non_empty_field(session, "value"));
    let session_kind = session.and_then(|session| str_field(session, "kind"));
    Some(HerdrAgent {
        pane_id: pane_id.to_owned(),
        workspace_id: workspace_id.to_owned(),
        kind: str_field(info, "agent").unwrap_or("unknown").to_owned(),
        status,
        name: non_empty_field(info, "name").map(str::to_owned),
        // herdr's stripped title reads best; the raw terminal title is the fallback.
        title: non_empty_field(info, "terminal_title_stripped")
            .or_else(|| non_empty_field(info, "terminal_title"))
            .map(str::to_owned),
        cwd: non_empty_field(info, "cwd").map(str::to_owned),
        focused: field(info, "focused").and_then(Value::as_bool),
        session_file: session_value
            .filter(|_| session_kind == Some("path"))
            .map(str::to_owned),
        session_id: session_value
            .filter(|_| session_kind == Some("id"))
            .map(str::to_owned),
        workspace_label: None,
        repo: None,
        branch: None,
        worktree_root: None,
        workspace_path: None,
    })
}

/// Workspace id to label; entries without a usable label are skipped.
pub(crate) fn parse_workspace_labels(result: &Value) -> HashMap<String, String> {
    field(result, "workspaces")
        .and_then(Value::as_array)
        .map_or_default(|list| {
            list.iter()
                .filter_map(|info| {
                    let id = str_field(info, "workspace_id")?;
                    let label = non_empty_field(info, "label")?;
                    Some((id.to_owned(), label.to_owned()))
                })
                .collect()
        })
}

/// Panes from a `pane.list` reply; an entry without a pane id is skipped.
pub(crate) fn parse_pane_list(result: &Value) -> Result<Vec<PaneFact>, HerdrError> {
    let list = field(result, "panes")
        .and_then(Value::as_array)
        .ok_or_else(HerdrError::invalid_reply)?;
    let owned = |info: &Value, key: &str| non_empty_field(info, key).map(str::to_owned);
    Ok(list
        .iter()
        .filter_map(|info| {
            let pane_id = str_field(info, "pane_id")?;
            // omp reports a path, Claude and agy an id: both are what omp-ngu.json records as `file`.
            let session_file = field(info, "agent_session")
                .and_then(|session| non_empty_field(session, "value"))
                .map(str::to_owned);
            Some(PaneFact {
                pane_id: pane_id.to_owned(),
                workspace_id: owned(info, "workspace_id"),
                terminal_id: owned(info, "terminal_id"),
                cwd: owned(info, "cwd"),
                label: owned(info, "label"),
                agent: owned(info, "agent"),
                session_file,
            })
        })
        .collect())
}

/// Adds the workspace label, checkout facts and open folder known so far.
pub(crate) fn decorate_agent(
    agent: &HerdrAgent,
    labels: &HashMap<String, String>,
    checkouts: &HashMap<String, Option<GitCheckout>>,
    folders: &HashMap<String, String>,
) -> HerdrAgent {
    let mut result = agent.clone();
    result.workspace_label = labels.get(&agent.workspace_id).cloned();
    if let Some(Some(checkout)) = agent.cwd.as_ref().and_then(|cwd| checkouts.get(cwd)) {
        result.repo.clone_from(&checkout.repo);
        result.branch.clone_from(&checkout.branch);
        result.worktree_root = Some(checkout.worktree_root.clone());
    }
    result.workspace_path = agent.cwd.as_ref().and_then(|cwd| folders.get(cwd)).cloned();
    result
}

/// The board's view of a sleeping session, decorated like an agent.
pub(crate) fn decorate_sleeping(
    session: &SleepingSession,
    labels: &HashMap<String, String>,
    checkouts: &HashMap<String, Option<GitCheckout>>,
    folders: &HashMap<String, String>,
) -> HerdrSleepingSession {
    let checkout = session
        .cwd
        .as_ref()
        .and_then(|cwd| checkouts.get(cwd))
        .and_then(Option::as_ref);
    HerdrSleepingSession {
        pane_id: session.pane_id.clone(),
        title: session.title.clone(),
        session_file: session.session_file.clone(),
        slept_at: session.slept_at.clone(),
        cwd: session.cwd.clone(),
        workspace_label: session
            .workspace_id
            .as_ref()
            .and_then(|id| labels.get(id))
            .cloned(),
        repo: checkout.and_then(|checkout| checkout.repo.clone()),
        branch: checkout.and_then(|checkout| checkout.branch.clone()),
        worktree_root: checkout.map(|checkout| checkout.worktree_root.clone()),
        workspace_path: session
            .cwd
            .as_ref()
            .and_then(|cwd| folders.get(cwd))
            .cloned(),
    }
}

/// One `git rev-parse` per cwd, run as `<git...> -C <cwd> <args>` without a shell.
/// `None` outside a checkout or when git fails.
pub(crate) async fn read_git_checkout(cwd: &str, git: &[String]) -> Option<GitCheckout> {
    let (program, prefix) = git.split_first()?;
    let mut command = Command::new(program);
    command
        .args(prefix)
        .arg("-C")
        .arg(cwd)
        .args([
            "rev-parse",
            "--show-toplevel",
            "--abbrev-ref",
            "HEAD",
            "--git-common-dir",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let output = tokio::time::timeout(GIT_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_git_checkout(Style::NATIVE, cwd, &String::from_utf8_lossy(&output.stdout))
}

/// Output lines follow the argument order: toplevel, HEAD name, common git dir.
pub(crate) fn parse_git_checkout(style: Style, cwd: &str, output: &str) -> Option<GitCheckout> {
    let mut lines = output
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line));
    let toplevel = lines.next().filter(|line| !line.is_empty())?;
    let head = lines.next().filter(|line| !line.is_empty())?;
    let common_dir = lines.next().filter(|line| !line.is_empty())?;
    // git prints a relative common dir (`.git`) relative to the directory it ran in: `cwd`.
    let worktree_root = resolve(style, cwd, toplevel);
    let repo = repo_name(style, &resolve(style, cwd, common_dir), &worktree_root);
    Some(GitCheckout {
        repo,
        // A detached HEAD prints the literal `HEAD`, so the roster shows no branch for it.
        branch: (head != "HEAD").then(|| head.to_owned()),
        worktree_root,
    })
}

/// `<repo>/.git` names `<repo>`, a bare `<name>.git` names `<name>`; else the checkout folder.
fn repo_name(style: Style, common_git_dir: &str, worktree_root: &str) -> Option<String> {
    let base = basename(style, common_git_dir);
    let name = if base == ".git" {
        basename(style, &dirname(style, common_git_dir)).to_owned()
    } else if let Some(stem) = base.strip_suffix(".git") {
        return Some(stem.to_owned());
    } else {
        basename(style, worktree_root).to_owned()
    };
    (!name.is_empty()).then_some(name)
}

/// An agent's `agent.list` entry by pane; a pane with no agent is not found.
pub(crate) fn find_listed_agent(result: &Value, pane_id: &str) -> Result<Value, HerdrError> {
    let list = field(result, "agents")
        .and_then(Value::as_array)
        .ok_or_else(HerdrError::invalid_reply)?;
    list.iter()
        .find(|entry| str_field(entry, "pane_id") == Some(pane_id))
        .cloned()
        .ok_or_else(|| HerdrError::new(Code::AgentNotFound, AGENT_NOT_FOUND_MESSAGE))
}

/// The foreground process's cwd; an omp process wins over the shell that started it.
pub(crate) fn foreground_process_cwd(result: &Value) -> Option<String> {
    let processes = field(result, "process_info")
        .and_then(|info| field(info, "foreground_processes"))
        .and_then(Value::as_array)?;
    let mut fallback = None;
    for entry in processes {
        let Some(cwd) = non_empty_field(entry, "cwd") else {
            continue;
        };
        if is_omp(&executable_base(entry)) {
            return Some(cwd.to_owned());
        }
        fallback.get_or_insert_with(|| cwd.to_owned());
    }
    fallback
}

/// `omp` or `omp.exe`, any case.
fn is_omp(base: &str) -> bool {
    base.eq_ignore_ascii_case("omp") || base.eq_ignore_ascii_case("omp.exe")
}

/// Last path segment of the process name, or of argv[0] when the name is missing.
fn executable_base(entry: &Value) -> String {
    let first = field(entry, "argv")
        .and_then(Value::as_array)
        .and_then(|argv| argv.first())
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let command = non_empty_field(entry, "name").or(first).unwrap_or_default();
    command
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// `read.text` of an `agent.read` reply.
pub(crate) fn read_text(result: &Value) -> Option<String> {
    field(result, "read")
        .and_then(|read| str_field(read, "text"))
        .map(str::to_owned)
}

/// `root_pane.pane_id` of a `tab.create` reply.
pub(crate) fn new_pane_id(result: &Value) -> Option<String> {
    field(result, "root_pane")
        .and_then(|pane| non_empty_field(pane, "pane_id"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_worktree_and_its_main_checkout_should_share_the_repo_name() {
        let checkout = parse_git_checkout(
            Style::Posix,
            "/r/pixel-agents/.worktrees/x",
            "/r/pixel-agents/.worktrees/x\nfeat/x\n/r/pixel-agents/.git\n",
        );
        assert_eq!(
            checkout,
            Some(GitCheckout {
                repo: Some("pixel-agents".to_owned()),
                branch: Some("feat/x".to_owned()),
                worktree_root: "/r/pixel-agents/.worktrees/x".to_owned(),
            })
        );
    }

    #[test]
    fn a_detached_head_should_have_no_branch() {
        let checkout = parse_git_checkout(Style::Posix, "/r/d", "/r/d\nHEAD\n.git\n");
        assert_eq!(checkout.and_then(|c| c.branch), None);
    }

    #[test]
    fn a_bare_repository_should_lose_its_git_suffix() {
        let checkout = parse_git_checkout(Style::Posix, "/r/feat", "/r/feat\nfeat\n/r/tool.git\n");
        assert_eq!(checkout.and_then(|c| c.repo).as_deref(), Some("tool"));
    }

    #[test]
    fn unknown_statuses_and_entries_without_pane_should_map_like_node() {
        let agents = parse_agent_list(&json!({ "agents": [
            { "pane_id": "wA:p2", "workspace_id": "wA", "agent_status": "mystery" },
            { "agent": "omp", "workspace_id": "wA" }
        ]}))
        .unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].status, HerdrAgentStatus::Unknown);
        assert_eq!(agents[0].kind, "unknown");
    }

    #[test]
    fn an_omp_process_should_win_over_the_shell() {
        let cwd = foreground_process_cwd(&json!({ "process_info": { "foreground_processes": [
            { "name": "cmd.exe", "cwd": "V:/repo/" },
            { "name": "C:/bin/OMP.EXE", "cwd": "V:/repo/sub" }
        ]}}));
        assert_eq!(cwd.as_deref(), Some("V:/repo/sub"));
    }
}
