//! The engine's answer to each project request type (`runProjectRequest` of `handler.ts`).

use serde_json::{Value, json};

use super::commands;
use super::comments::{check_comment, plan_comment};
use super::compare::compare_branches;
use super::diff::{DIFF_MAX_BYTES, DiffInput, read_checkout_diff};
use super::engine::{Call, NO_TREE, ProjectsEngine};
use super::error::ProjectError;
use super::image::{attachment_dir, save_prompt_image};
use super::merge::preview_merge;
use super::replies::{command_for, command_result, text};
use super::session_link::SessionLink;
use super::session_start::{start_session, task_name};
use super::session_stop::{StopDeps, kill_tree, pid_to_stop, probe, protected_pids, session_alive};
use super::session_wake::wake_session;
use super::settings::{Change, apply_effective, change, resolve};
use super::source::{LedgerLink, Reach};
use super::squad::valid_setting;
use super::stopped::{StoppedListRequest, list_stopped_sessions};
use super::tree::with_dead_processes_ended;

const NO_LEDGER: &str = "Sổ hoạt động chưa được kết nối.";
const BAD_VALUE: &str = "Giá trị cài đặt không hợp lệ.";
const NOT_DELIVERED: &str = "Không gửi được nhận xét tới phiên.";
const NO_CLOUD: &str = "Chưa nối được tới máy cloud để gửi ảnh.";
/// Every event the ledger holds (`createProjectDiffServices`' `events`).
const ALL_EVENTS_SINCE: &str = "1970-01-01T00:00:00.000Z";

impl ProjectsEngine {
    fn ledger_link(&self, refusal: &str) -> Result<&LedgerLink, ProjectError> {
        self.link
            .as_ref()
            .ok_or_else(|| ProjectError::user(refusal))
    }

    /// Create, rename, delete or move a node; then the command's result and a fresh tree.
    pub(super) async fn node_command(
        &self,
        kind: &str,
        call: &Call<'_>,
    ) -> Result<(), ProjectError> {
        let store = &self.reads.store;
        let node_id = match kind {
            "projectNodeCreate" => Some(commands::create(store, call.msg).await?),
            "projectNodeUpdate" => commands::update(store, call.msg).await.map(|()| None)?,
            "projectNodeDelete" => commands::delete(store, call.msg).await.map(|()| None)?,
            _ => commands::move_node(store, call.msg).await.map(|()| None)?,
        };
        let node_id = node_id.or_else(|| text(call.msg, "nodeId").map(str::to_owned));
        let command = command_for(kind);
        call.send(command_result(
            &call.request_id,
            command,
            true,
            "",
            node_id.as_deref(),
        ));
        // A folder that changed Project inherits different values: reapply them.
        if kind == "projectNodeMove" {
            let tree = self.full_tree(call.ports).await?;
            apply_effective(&self.settings, &tree.nodes, call.ports).await?;
        }
        self.send_tree(call, true).await
    }

    pub(super) async fn diff(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let tree = self.full_tree(call.ports).await?;
        let link = self.ledger_link(NO_TREE)?;
        let checkout = text(call.msg, "checkout").unwrap_or_default();
        let events = link.checkout_edits(ALL_EVENTS_SINCE, checkout);
        let sessions = link.session_rows();
        let input = DiffInput {
            nodes: &tree.nodes,
            events: &events,
            sessions: &sessions,
            max_bytes: DIFF_MAX_BYTES,
        };
        let source = self.source(link, call.ports, Reach::Full);
        call.send_with_id(read_checkout_diff(&source, call.msg, &input).await?);
        Ok(())
    }

    pub(super) async fn comment(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        check_comment(call.msg)?;
        let tree = self.full_tree(call.ports).await?;
        let delivery = plan_comment(call.msg, &tree.nodes)?;
        if delivery.board {
            call.ports
                .send_board_prompt(&delivery.session_id, &delivery.text)
                .await?;
        } else {
            let link = self.ledger_link(NO_TREE)?;
            link.ledger
                .send_message(&delivery.session_id, &delivery.text)
                .await
                .map_err(|reason| {
                    ProjectError::User(reason.unwrap_or_else(|| NOT_DELIVERED.to_owned()))
                })?;
        }
        call.send(command_result(&call.request_id, "comment", true, "", None));
        Ok(())
    }

    pub(super) async fn settings_request(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let tree = self.full_tree(call.ports).await?;
        let targets = call.ports.folder_settings().await?;
        let node_id = call.msg.get("nodeId");
        let resolved = resolve(&self.settings, &tree.nodes, node_id, &targets).await?;
        let mut reply = json!({
            "type": "projectSettings",
            "requestId": call.request_id,
            "values": resolved.values,
            "sources": resolved.sources,
        });
        if let (Some(id), Some(object)) = (node_id, reply.as_object_mut()) {
            object.insert("nodeId".to_owned(), id.clone());
        }
        call.send(reply);
        Ok(())
    }

    pub(super) async fn settings_change(
        &self,
        kind: &str,
        call: &Call<'_>,
    ) -> Result<(), ProjectError> {
        let value = call.msg.get("value").unwrap_or(&Value::Null);
        let set = kind == "projectSettingsSet";
        let field = text(call.msg, "field").unwrap_or_default();
        if set && !valid_setting(field, value) {
            return Err(ProjectError::user(BAD_VALUE));
        }
        let tree = self.full_tree(call.ports).await?;
        let targets = call.ports.folder_settings().await?;
        let how = if set {
            Change::Set(value)
        } else {
            Change::Clear
        };
        change(&self.settings, &tree.nodes, call.msg, &targets, how).await?;
        apply_effective(&self.settings, &tree.nodes, call.ports).await?;
        call.send(command_result(
            &call.request_id,
            command_for(kind),
            true,
            "",
            None,
        ));
        Ok(())
    }

    pub(super) async fn session_start(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        task_name(call.msg)?;
        let tree = self.full_tree(call.ports).await?;
        let link = SessionLink {
            engine: self,
            ports: call.ports,
        };
        let report = |stage: &'static str| {
            call.send(json!({ "type": "projectSessionProgress", "requestId": call.request_id, "stage": stage }));
        };
        let result = start_session(call.msg, &tree.nodes, &self.runner, &link, &report).await?;
        call.send_with_id(result);
        self.send_tree(call, true).await
    }

    /// Kills the session's process tree in the background; no tree follows (as in Node).
    pub(super) fn session_stop(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let link = self.ledger_link(NO_LEDGER)?;
        let session_id = text(call.msg, "sessionId").unwrap_or_default();
        let protected = protected_pids(&call.ports.replica());
        let deps = StopDeps {
            probe: &probe,
            protected: &protected,
        };
        let pid = pid_to_stop(session_id, &link.fresh_session_rows(), &deps)?;
        kill_tree(pid);
        call.send(command_result(&call.request_id, "stop", true, "", None));
        Ok(())
    }

    pub(super) async fn session_wake(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let link = self.ledger_link(NO_LEDGER)?;
        // A killed session never wrote its end: its dead process is what says it ended.
        let rows = with_dead_processes_ended(link.fresh_session_rows(), |pid, row| {
            Some(session_alive(&probe(pid), row))
        });
        let session_id = text(call.msg, "sessionId").unwrap_or_default();
        let prompt = text(call.msg, "prompt").unwrap_or_default();
        let ports = SessionLink {
            engine: self,
            ports: call.ports,
        };
        let is_directory = |folder: &str| std::path::Path::new(folder).is_dir();
        let target = wake_session(session_id, prompt, &rows, &ports, &is_directory).await?;
        let mut reply = command_result(&call.request_id, "wake", true, "", None);
        if let Some(object) = reply.as_object_mut() {
            object.extend(target);
        }
        call.send(reply);
        self.send_tree(call, true).await
    }

    pub(super) async fn stopped(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let link = self.ledger_link(NO_TREE)?;
        let source = self.source(link, call.ports, Reach::Full);
        let herdr = self.tree_request(call.ports).herdr_sessions;
        let request = StoppedListRequest {
            cursor: text(call.msg, "cursor").map(str::to_owned),
            limit: call.msg.get("limit").and_then(Value::as_f64),
            query: text(call.msg, "query").map(str::to_owned),
        };
        let page = list_stopped_sessions(&source, &herdr, &request).await?;
        let mut reply =
            serde_json::to_value(&page).map_err(|error| ProjectError::Plain(error.to_string()))?;
        if let Some(object) = reply.as_object_mut() {
            object.insert("type".to_owned(), json!("projectStoppedPage"));
            object.insert("requestId".to_owned(), json!(call.request_id));
            object.insert("ok".to_owned(), json!(true));
        }
        call.send(reply);
        Ok(())
    }

    /// `savePromptImageFor`: kept here, and on the cloud machine the prompt goes to, if any.
    pub(super) async fn image_save(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let machine = call.msg.get("machine");
        if machine.is_some() && self.fleet.is_none() {
            return Err(ProjectError::user(NO_CLOUD));
        }
        let local = save_prompt_image(call.msg, &attachment_dir(&self.home)).await?;
        let path = match (machine, &self.fleet) {
            (Some(machine), Some(fleet)) => {
                let name = local
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let data = text(call.msg, "dataBase64").unwrap_or_default();
                let machine = machine.as_str().unwrap_or_default();
                fleet
                    .upload_image(machine, &name.unwrap_or_default(), data)
                    .await
                    .map_err(ProjectError::Plain)?
            }
            _ => local.to_string_lossy().into_owned(),
        };
        call.send(
            json!({ "type": "projectImageSaved", "requestId": call.request_id, "path": path }),
        );
        Ok(())
    }

    pub(super) async fn merge_preview(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let tree = self.full_tree(call.ports).await?;
        let source = self.source(self.ledger_link(NO_TREE)?, call.ports, Reach::Full);
        call.send_with_id(preview_merge(&source, call.msg, &tree.nodes).await?);
        Ok(())
    }

    pub(super) async fn branch_compare(&self, call: &Call<'_>) -> Result<(), ProjectError> {
        let tree = self.full_tree(call.ports).await?;
        let source = self.source(self.ledger_link(NO_TREE)?, call.ports, Reach::Full);
        call.send_with_id(compare_branches(&source, call.msg, &tree.nodes).await?);
        Ok(())
    }
}
