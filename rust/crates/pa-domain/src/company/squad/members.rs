//! Port of `squadMembers` and `samePath` of `squadWiring.ts`: the folder's team as the leader sees
//! it, from the herdr panes tagged with the folder and the omp sessions the coordinator reports.

use std::collections::HashMap;

use pa_protocol::messages::{WorkItemAssignee, WorkItemAssigneeKind, WorkItemStatus};
use serde::Deserialize;

use super::model::{MemberKind, SquadMember};
use crate::company::work_items::model::{AgentObservation, assignee_key, observe_session_status};

/// The herdr pane fields the team needs.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentView {
    /// The herdr pane id.
    pub pane_id: String,
    /// The name the user gave it.
    #[serde(default)]
    pub name: Option<String>,
    /// Its status as reported.
    pub status: String,
    /// Its working directory.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Its title.
    #[serde(default)]
    pub title: Option<String>,
    /// The repo it works in; none means the folder root.
    #[serde(default)]
    pub repo: Option<String>,
    /// Its git branch.
    #[serde(default)]
    pub branch: Option<String>,
    /// The folder the pane was opened in, as herdr tags it.
    #[serde(default)]
    pub workspace_path: Option<String>,
}

/// What the herdr link answers at one moment.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HerdrView {
    /// Whether herdr answered.
    pub available: bool,
    /// The omp agents a row may name.
    pub agents: Vec<AgentView>,
}

/// The omp session fields the team needs.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SessionView {
    /// The id.
    pub id: String,
    /// The short code the board shows.
    pub code: String,
    /// The name the user gave it.
    pub name: String,
    /// Its status as reported.
    pub status: String,
}

/// A role note the user gave one agent.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RoleView {
    /// The omp agent it runs under; none means the default worker.
    pub agent: WorkItemAssignee,
    /// The note itself.
    pub description: String,
}

/// The item fields the team counts.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MemberItem {
    /// The #n.
    pub sequence: i64,
    /// Who it goes to.
    pub assignee: WorkItemAssignee,
    /// Its status as reported.
    pub status: WorkItemStatus,
}

/// Where the team comes from.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberSources {
    /// The folder path.
    pub workspace_path: String,
    /// `None` when no herdr link runs: the team then has omp sessions only.
    pub herdr: Option<HerdrView>,
    /// The omp sessions of the folder.
    pub sessions: Vec<SessionView>,
    /// The role notes the user set.
    pub roles: Vec<RoleView>,
    /// The work items of the folder.
    pub items: Vec<MemberItem>,
}

/// The folder's team: herdr panes tagged with this folder, then the omp sessions the coordinator
/// still reports, each with its role note and how many items it holds.
#[must_use]
pub fn squad_members(sources: &MemberSources) -> Vec<SquadMember> {
    let roles: HashMap<String, &str> = sources
        .roles
        .iter()
        .map(|role| (assignee_key(&role.agent), role.description.as_str()))
        .collect();
    let mut queued: HashMap<String, i64> = HashMap::new();
    let mut current: HashMap<String, i64> = HashMap::new();
    for item in &sources.items {
        let key = assignee_key(&item.assignee);
        if matches!(
            item.status,
            WorkItemStatus::Queued | WorkItemStatus::Running | WorkItemStatus::NeedsInput
        ) {
            *queued.entry(key.clone()).or_default() += 1;
        }
        if matches!(
            item.status,
            WorkItemStatus::Running | WorkItemStatus::NeedsInput
        ) {
            current.entry(key).or_insert(item.sequence);
        }
    }
    let member = |reference: String, kind, assignee, label: String, status: &str| SquadMember {
        role: roles
            .get(&reference)
            .map_or_else(String::new, |role| (*role).to_owned()),
        queued: queued.get(&reference).copied().unwrap_or(0),
        current_item: current.get(&reference).copied(),
        reference,
        kind,
        assignee,
        label,
        status: status.to_owned(),
        repo: None,
        branch: None,
        cwd: None,
        title: None,
    };
    let mut members = Vec::new();
    if let Some(roster) = sources.herdr.as_ref().filter(|roster| roster.available) {
        for agent in &roster.agents {
            let tagged = agent
                .workspace_path
                .as_deref()
                .is_some_and(|path| same_path(path, &sources.workspace_path));
            if !tagged {
                continue;
            }
            let assignee = WorkItemAssignee {
                kind: WorkItemAssigneeKind::Herdr,
                pane_id: Some(agent.pane_id.clone()),
                session_id: None,
            };
            let reference = assignee_key(&assignee);
            let label = agent.name.clone().unwrap_or_else(|| agent.pane_id.clone());
            members.push(SquadMember {
                repo: agent.repo.clone(),
                branch: agent.branch.clone(),
                cwd: agent.cwd.clone(),
                title: agent.title.clone(),
                ..member(reference, MemberKind::Herdr, assignee, label, &agent.status)
            });
        }
    }
    for session in &sources.sessions {
        if observe_session_status(&session.status) == AgentObservation::Gone {
            continue;
        }
        let assignee = WorkItemAssignee {
            kind: WorkItemAssigneeKind::Session,
            pane_id: None,
            session_id: Some(session.id.clone()),
        };
        let reference = assignee_key(&assignee);
        let label = if session.name.is_empty() {
            session.code.clone()
        } else {
            session.name.clone()
        };
        members.push(member(
            reference,
            MemberKind::Session,
            assignee,
            label,
            &session.status,
        ));
    }
    members
}

/// Compares two folder paths as the board's assignee picker does: slashes and case do not matter.
#[must_use]
pub fn same_path(left: &str, right: &str) -> bool {
    canonical(left) == canonical(right)
}

fn canonical(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}
