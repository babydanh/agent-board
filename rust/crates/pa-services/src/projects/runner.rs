//! What the session commands run and call: programs (git, a worktree's setup script) through the
//! bounded runner, and the launchers (a board chat, a herdr agent or wrapped CLI) behind one seam.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::ledger::process::{RunOptions, RunResult, run};

use super::error::ProjectError;
use super::ports::ReopenedChat;
use super::tree::Fut;

/// Output a session command keeps of a program it runs.
pub(crate) const MAX_PROCESS_OUTPUT_BYTES: usize = 1024 * 1024;

/// Runs a program by argv in a folder (`ProcessRunner` with `okCodes: [0]`).
pub(crate) trait Runner: Send + Sync {
    fn run<'a>(&'a self, argv: &'a [String], cwd: &'a str, timeout: Duration)
    -> Fut<'a, RunResult>;
}

/// The real runner: argv only, bounded output, no console window, killed on timeout or drop.
/// `env` is set on top of the inherited environment (empty in production).
#[derive(Debug, Clone, Default)]
pub(crate) struct ProcessRunner {
    pub(crate) env: Vec<(String, String)>,
}

impl Runner for ProcessRunner {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        cwd: &'a str,
        timeout: Duration,
    ) -> Fut<'a, RunResult> {
        Box::pin(async move {
            let env: Vec<(&str, &str)> = self
                .env
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            let (program, rest) = argv.split_at(argv.len().min(1));
            let options = RunOptions {
                cwd: Some(Path::new(cwd)),
                timeout,
                ok_codes: &[0],
                max_bytes: MAX_PROCESS_OUTPUT_BYTES,
                env: &env,
            };
            run(program, rest, &options).await
        })
    }
}

/// A live herdr agent: its pane and working folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LiveAgent {
    pub(crate) pane_id: String,
    pub(crate) cwd: String,
}

/// What starting or waking a session calls besides programs (`ProjectSessionServices`).
pub(crate) trait SessionPorts: Send + Sync {
    /// The live herdr agent under this name, if any (`findAgent`).
    fn find_agent(&self, name: &str) -> Option<LiveAgent>;
    /// The folder node's effective `worktreePrepare` (`effectiveSettings(nodeId).worktreePrepare`).
    fn prepare_script<'a>(
        &'a self,
        folder_id: &'a str,
    ) -> Fut<'a, Result<Option<Value>, ProjectError>>;
    /// A new board chat in `folder`, working in `cwd`; its board session id.
    fn open_chat<'a>(
        &'a self,
        folder: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<String, ProjectError>>;
    /// The board chat that ran a native session, reopened with `prompt`, if one did.
    fn reopen_board_chat<'a>(
        &'a self,
        native_session_id: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<Option<ReopenedChat>, ProjectError>>;
    /// herdr `startAgent {cwd, kind, name, args?, prompt?}`: the pane id, or the refusal's text.
    fn start_agent(&self, input: Value) -> Fut<'_, Result<String, String>>;
    /// herdr `startCli {cwd, name, command, prompt?}`: the pane id, or the refusal's text.
    fn start_cli(&self, input: Value) -> Fut<'_, Result<String, String>>;
}
