//! What a session start or wake calls, over the real services: herdr for agents and wrapped CLIs,
//! Node (through the ports) for board chats, the runtime's tree for a folder's setup script.

use serde_json::Value;

use super::engine::ProjectsEngine;
use super::error::ProjectError;
use super::ports::{NodePorts, ReopenedChat};
use super::runner::{LiveAgent, SessionPorts};
use super::tree::Fut;

/// herdr's `NOT_CONNECTED_MESSAGE`: no herdr link in this host.
const NO_HERDR: &str = "Chưa kết nối tới herdr.";

/// `createProjectSessionRuntime`'s services for one request.
pub(crate) struct SessionLink<'a> {
    pub(crate) engine: &'a ProjectsEngine,
    pub(crate) ports: &'a dyn NodePorts,
}

impl SessionPorts for SessionLink<'_> {
    fn find_agent(&self, name: &str) -> Option<LiveAgent> {
        let roster = self.engine.herdr.as_ref()?.roster();
        let agent = roster
            .get("agents")?
            .as_array()?
            .iter()
            .find(|agent| agent.get("name").and_then(Value::as_str) == Some(name))?;
        let text = |key: &str| {
            agent
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Some(LiveAgent {
            pane_id: text("paneId"),
            cwd: text("cwd"),
        })
    }

    fn prepare_script<'a>(
        &'a self,
        folder_id: &'a str,
    ) -> Fut<'a, Result<Option<Value>, ProjectError>> {
        Box::pin(async move {
            let nodes = self.engine.runtime_nodes(self.ports).await?;
            self.engine
                .effective_prepare(self.ports, &nodes, folder_id)
                .await
        })
    }

    fn open_chat<'a>(
        &'a self,
        folder: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<String, ProjectError>> {
        self.ports.open_chat(folder, cwd, prompt)
    }

    fn reopen_board_chat<'a>(
        &'a self,
        native_session_id: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<Option<ReopenedChat>, ProjectError>> {
        self.ports.reopen_board_chat(native_session_id, cwd, prompt)
    }

    fn start_agent(&self, input: Value) -> Fut<'_, Result<String, String>> {
        Box::pin(async move {
            match &self.engine.herdr {
                Some(herdr) => herdr.start_agent_with(input).await,
                None => Err(NO_HERDR.to_owned()),
            }
        })
    }

    fn start_cli(&self, input: Value) -> Fut<'_, Result<String, String>> {
        Box::pin(async move {
            match &self.engine.herdr {
                Some(herdr) => herdr.start_cli_with(input).await,
                None => Err(NO_HERDR.to_owned()),
            }
        })
    }
}
