//! Fakes of Node's side for the engine tests: the ports (replica and reverse calls, recorded) and
//! the reply sink.

use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::error::ProjectError;
use super::ports::{FolderSettings, NodePorts, NodeReplica, ReopenedChat, ReplySink};
use super::runner::{LiveAgent, SessionPorts};
use super::tree::Fut;

/// Node's ports, recording every call.
#[derive(Default)]
pub(crate) struct FakePorts {
    pub(crate) replica: Arc<NodeReplica>,
    pub(crate) folders: Vec<FolderSettings>,
    pub(crate) reopened: Option<ReopenedChat>,
    pub(crate) opened: Mutex<Vec<(String, String, String)>>,
    pub(crate) prompts: Mutex<Vec<(String, String)>>,
    pub(crate) applied: Mutex<Vec<(String, Value)>>,
}

impl NodePorts for FakePorts {
    fn replica(&self) -> Arc<NodeReplica> {
        Arc::clone(&self.replica)
    }

    fn open_chat<'a>(
        &'a self,
        folder: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<String, ProjectError>> {
        let call = (folder.to_owned(), cwd.to_owned(), prompt.to_owned());
        self.opened.lock().unwrap().push(call);
        Box::pin(async { Ok("board-session-1".to_owned()) })
    }

    fn reopen_board_chat<'a>(
        &'a self,
        _native_session_id: &'a str,
        _cwd: &'a str,
        _prompt: &'a str,
    ) -> Fut<'a, Result<Option<ReopenedChat>, ProjectError>> {
        let reopened = self.reopened.clone();
        Box::pin(async move { Ok(reopened) })
    }

    fn send_board_prompt<'a>(
        &'a self,
        session_id: &'a str,
        text: &'a str,
    ) -> Fut<'a, Result<(), ProjectError>> {
        self.prompts
            .lock()
            .unwrap()
            .push((session_id.to_owned(), text.to_owned()));
        Box::pin(async { Ok(()) })
    }

    fn folder_settings(&self) -> Fut<'_, Result<Vec<FolderSettings>, ProjectError>> {
        let folders = self.folders.clone();
        Box::pin(async move { Ok(folders) })
    }

    fn apply_settings<'a>(
        &'a self,
        folder: &'a str,
        settings: &'a Value,
    ) -> Fut<'a, Result<(), ProjectError>> {
        self.applied
            .lock()
            .unwrap()
            .push((folder.to_owned(), settings.clone()));
        Box::pin(async { Ok(()) })
    }
}

/// The replies of one call, in order.
#[derive(Default)]
pub(crate) struct FakeSink(pub(crate) Mutex<Vec<Value>>);

impl ReplySink for FakeSink {
    fn send(&self, message: Value) {
        self.0.lock().unwrap().push(message);
    }
}

impl FakeSink {
    pub(crate) fn replies(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }
}

/// The session services, recording starts; herdr answers with `pane` or refuses with `refusal`.
#[derive(Default)]
pub(crate) struct FakeSessions {
    pub(crate) agents: Mutex<Vec<(String, LiveAgent)>>,
    pub(crate) script: Option<Value>,
    pub(crate) refusal: Option<String>,
    pub(crate) reopened: Option<ReopenedChat>,
    pub(crate) started: Mutex<Vec<Value>>,
    pub(crate) chats: Mutex<Vec<(String, String, String)>>,
}

impl SessionPorts for FakeSessions {
    fn find_agent(&self, name: &str) -> Option<LiveAgent> {
        let agents = self.agents.lock().unwrap();
        agents
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, agent)| agent.clone())
    }

    fn prepare_script<'a>(
        &'a self,
        _folder_id: &'a str,
    ) -> Fut<'a, Result<Option<Value>, ProjectError>> {
        let script = self.script.clone();
        Box::pin(async move { Ok(script) })
    }

    fn open_chat<'a>(
        &'a self,
        folder: &'a str,
        cwd: &'a str,
        prompt: &'a str,
    ) -> Fut<'a, Result<String, ProjectError>> {
        self.chats
            .lock()
            .unwrap()
            .push((folder.to_owned(), cwd.to_owned(), prompt.to_owned()));
        Box::pin(async { Ok("board-session-1".to_owned()) })
    }

    fn reopen_board_chat<'a>(
        &'a self,
        _native_session_id: &'a str,
        _cwd: &'a str,
        _prompt: &'a str,
    ) -> Fut<'a, Result<Option<ReopenedChat>, ProjectError>> {
        let reopened = self.reopened.clone();
        Box::pin(async move { Ok(reopened) })
    }

    fn start_agent(&self, input: Value) -> Fut<'_, Result<String, String>> {
        self.start(input)
    }

    fn start_cli(&self, input: Value) -> Fut<'_, Result<String, String>> {
        self.start(input)
    }
}

impl FakeSessions {
    fn start(&self, input: Value) -> Fut<'_, Result<String, String>> {
        self.started.lock().unwrap().push(input);
        let answer = self
            .refusal
            .clone()
            .map_or_else(|| Ok("pane-7".to_owned()), Err);
        Box::pin(async move { answer })
    }
}
