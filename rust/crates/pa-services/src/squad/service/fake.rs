//! In-memory ports for the squad service's tests: the work items are a fixed view the test edits,
//! the leader answers what the test queued (or waits for the abort), and saves are recorded.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pa_domain::company::squad::model::{ParsedSquadFile, SquadFile, SquadMember, parse_squad_file};
use pa_domain::company::work_items::settings::squad_settings_default;
use pa_protocol::messages::{CompanyWorkItemsMessage, WorkItemAssignee, WorkItemAssigneeKind};
use pa_rpc::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::super::lock;
use crate::squad::ports::{Abort, LeaderFailure, LeaderTurn, PortError, SquadPorts};
use crate::work_items::WorkItemsView;

pub(super) const T0: i64 = 1_777_622_400_000; // 2026-05-01T08:00:00.000Z

/// The leader's queued answers; a turn with none waits for the next one or its abort.
#[derive(Default)]
pub(super) struct LeaderQueue {
    replies: Mutex<VecDeque<Result<String, LeaderFailure>>>,
    replied: Notify,
}

/// What the fake serves and records.
pub(super) struct Fake {
    pub view: Mutex<WorkItemsView>,
    pub members: Mutex<Vec<SquadMember>>,
    pub leader: Arc<LeaderQueue>,
    pub turns: Mutex<Vec<LeaderTurn>>,
    pub created: Mutex<Vec<(Value, String)>>,
    pub create_error: Mutex<Option<PortError>>,
    pub file: Mutex<Option<Value>>,
    pub saves: Mutex<Vec<SquadFile>>,
    pub fail_saves: AtomicBool,
    pub states: Mutex<Vec<(u64, Value)>>,
    pub lives: Mutex<Vec<Value>>,
    pub compact: Mutex<HashSet<String>>,
    pub clock: AtomicI64,
    pub ids: AtomicU64,
}

pub(super) fn member(session: &str) -> SquadMember {
    serde_json::from_value(json!({
        "ref": format!("session:{session}"),
        "kind": "session",
        "assignee": { "kind": "session", "sessionId": session },
        "label": "Phiên A",
        "status": "idle",
        "role": "",
        "queued": 0,
    }))
    .unwrap_or_else(|error| panic!("member: {error}"))
}

fn empty_view() -> WorkItemsView {
    let message = CompanyWorkItemsMessage {
        workspace_path: "/work/folder".to_owned(),
        revision: 0,
        items: Vec::new(),
        cloud_issues: None,
        roles: Vec::new(),
        settings: squad_settings_default(),
        claude_status: None,
        claude_mcp_servers: Vec::new(),
        parked_session_ids: None,
        repos: Vec::new(),
        agents: Vec::new(),
    };
    WorkItemsView {
        message,
        archived: Vec::new(),
    }
}

impl Fake {
    pub(super) fn new() -> Arc<Self> {
        let fake = Arc::new(Self {
            view: Mutex::new(empty_view()),
            members: Mutex::new(vec![member("s1")]),
            leader: Arc::default(),
            turns: Mutex::default(),
            created: Mutex::default(),
            create_error: Mutex::default(),
            file: Mutex::default(),
            saves: Mutex::default(),
            fail_saves: AtomicBool::new(false),
            states: Mutex::default(),
            lives: Mutex::default(),
            compact: Mutex::default(),
            clock: AtomicI64::new(T0),
            ids: AtomicU64::new(0),
        });
        // A regular run unless a test turns compact squads on.
        lock(&fake.view).message.settings.compact_squad = false;
        fake
    }

    /// Queues the leader's next answer.
    pub(super) fn reply(&self, answer: Result<String, LeaderFailure>) {
        lock(&self.leader.replies).push_back(answer);
        self.leader.replied.notify_waiters();
    }

    pub(super) fn last_file(&self) -> Option<SquadFile> {
        lock(&self.saves).last().cloned()
    }

    pub(super) fn last_state(&self) -> Value {
        lock(&self.states)
            .last()
            .map_or(Value::Null, |(_, state)| state.clone())
    }
}

/// A session assignee, as rows and items name it.
pub(super) fn session(id: &str) -> WorkItemAssignee {
    WorkItemAssignee {
        kind: WorkItemAssigneeKind::Session,
        pane_id: None,
        session_id: Some(id.to_owned()),
    }
}

impl SquadPorts for Fake {
    fn work_items(&self) -> WorkItemsView {
        lock(&self.view).clone()
    }

    fn create_work_items(
        &self,
        drafts: Value,
        squad_run_id: &str,
    ) -> BoxFuture<Result<Vec<String>, PortError>> {
        let error = lock(&self.create_error).clone();
        let count = drafts.as_array().map_or(0, Vec::len);
        lock(&self.created).push((drafts, squad_run_id.to_owned()));
        Box::pin(async move {
            match error {
                Some(error) => Err(error),
                None => Ok((0..count).map(|n| format!("item-{n}")).collect()),
            }
        })
    }

    fn members(&self, _view: &WorkItemsView) -> Vec<SquadMember> {
        lock(&self.members).clone()
    }

    fn leader(&self, turn: LeaderTurn, abort: Abort) -> BoxFuture<Result<String, LeaderFailure>> {
        lock(&self.turns).push(turn);
        let queue = Arc::clone(&self.leader);
        Box::pin(async move {
            loop {
                let wait = queue.replied.notified();
                if let Some(answer) = lock(&queue.replies).pop_front() {
                    return answer;
                }
                tokio::select! {
                    () = wait => {}
                    () = abort.aborted() => return Err(LeaderFailure::Other("aborted".to_owned())),
                }
            }
        })
    }

    fn load(&self) -> BoxFuture<Result<ParsedSquadFile, String>> {
        let raw = lock(&self.file).clone();
        Box::pin(async move { Ok(parse_squad_file(raw.as_ref())) })
    }

    fn save(&self, file: SquadFile) -> BoxFuture<Result<(), String>> {
        let failed = self.fail_saves.load(Ordering::SeqCst);
        if !failed {
            lock(&self.saves).push(file);
        }
        Box::pin(async move {
            if failed {
                Err("disk full".to_owned())
            } else {
                Ok(())
            }
        })
    }

    fn publish_state(&self, version: u64, message: Value) {
        lock(&self.states).push((version, message));
    }

    fn publish_live(&self, message: Value) {
        lock(&self.lives).push(message);
    }

    fn set_compact_proposals(&self, ids: HashSet<String>) {
        *lock(&self.compact) = ids;
    }

    fn now(&self) -> i64 {
        self.clock.fetch_add(1000, Ordering::SeqCst)
    }

    fn new_id(&self) -> String {
        let n = self.ids.fetch_add(1, Ordering::SeqCst) + 1;
        format!("00000000-0000-4000-8000-{n:012}")
    }
}
