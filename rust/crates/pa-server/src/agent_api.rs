//! The `/api/agent/*` routes under `--engine rust` (task 3.10 c): a port of
//! `server/src/agentApi/agentApi.ts` and its wiring (`httpServer.ts:207-213, 296-320`).
//!
//! The caller names itself by its herdr pane id and its working directory. Three answers: every
//! live session and open work item (`status`), the caller's own items (`task`), and a progress
//! note written onto one item (`report`). The Bearer check is the front door's.
//!
//! Scope: one [`AgentApi`] per board process, over its company core; nothing is kept
//! between requests.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::company::dispatch::Company;

/// `AGENT_NOTE_MAX_CHARS`.
pub const NOTE_MAX_CHARS: usize = 2000;
/// Work item states `board status` lists as open.
const OPEN: [&str; 4] = ["queued", "running", "needs_input", "review"];
/// Bound on the slice calls (Node passes none to the projects call; a minute bounds a stuck one).
const CALL_DEADLINE: Duration = Duration::from_secs(60);
/// What `fleet.branchCollisions` falls back to (`EMPTY_ANALYSIS`).
fn empty_analysis() -> Value {
    json!({ "analyses": [], "pending": true, "pairs": 0, "conflicts": 0 })
}

/// `pathKey` of the agent API: separators unified, no trailing slash, lower case.
fn path_key(value: &str) -> String {
    value
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

/// Whether one path is the other or lies inside it.
fn same_tree(a: &str, b: &str) -> bool {
    let (left, right) = (path_key(a), path_key(b));
    left == right
        || left.starts_with(&format!("{right}/"))
        || right.starts_with(&format!("{left}/"))
}

/// `callerOf`: `pane` and `cwd`, trimmed, when they are non-empty strings.
#[must_use]
pub fn caller_of(fields: &Map<String, Value>) -> Map<String, Value> {
    let mut caller = Map::new();
    for (from, to) in [("pane", "paneId"), ("cwd", "cwd")] {
        if let Some(text) = fields
            .get(from)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            caller.insert(to.to_owned(), json!(text));
        }
    }
    caller
}

/// A query string as Node's parser reads it: a key given twice is an array, so no caller field.
#[must_use]
pub fn query_fields(query: Option<&str>) -> Map<String, Value> {
    let mut fields = Map::new();
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let key = key.into_owned();
        let repeated = fields.contains_key(&key);
        fields.insert(key, if repeated { json!([]) } else { json!(value) });
    }
    fields
}

/// `sessionRows`: each session node with the folder it sits under.
#[must_use]
pub fn session_rows(nodes: &[Value]) -> Vec<Value> {
    let by_id = |id: &Value| nodes.iter().find(|n| n["id"] == *id && !id.is_null());
    let folder_of = |node: &Value| {
        let mut parent = by_id(&node["parentId"]);
        let mut hops = 0;
        while let Some(p) = parent {
            if p["kind"] == "folder" {
                return p["path"]
                    .as_str()
                    .or_else(|| p["name"].as_str())
                    .unwrap_or_default()
                    .to_owned();
            }
            hops += 1;
            if hops > nodes.len() {
                break; // a cycle: Node would loop; there is no folder above it
            }
            parent = by_id(&p["parentId"]);
        }
        String::new()
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    nodes
        .iter()
        .filter(|n| n["kind"] == "session")
        .map(|node| {
            let title = node["title"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map_or_else(|| text(&node["name"]), str::to_owned);
            let agent = node["agentKind"]
                .as_str()
                .or_else(|| node["engine"].as_str())
                .unwrap_or_default();
            let mut row = json!({
                "folder": folder_of(node), "agent": agent, "state": text(&node["state"]),
                "title": title, "cwd": text(&node["path"]),
            });
            for (from, to) in [
                ("herdrPaneId", "paneId"),
                ("progress", "progress"),
                ("request", "request"),
                ("lastRequest", "lastRequest"),
                ("interrupted", "interrupted"),
            ] {
                if let Some(value) = node.get(from).filter(|v| !v.is_null()) {
                    row[to] = value.clone();
                }
            }
            row
        })
        .collect()
}

/// `itemsFor`: given to the caller's pane, or worked in a worktree it stands in.
#[must_use]
pub fn items_for(caller: &Map<String, Value>, items: &[Value]) -> Vec<Value> {
    let pane = caller.get("paneId").and_then(Value::as_str);
    let cwd = caller.get("cwd").and_then(Value::as_str);
    items
        .iter()
        .filter(|item| {
            let assignee = &item["assignee"];
            if pane.is_some() && assignee["kind"] == "herdr" && assignee["paneId"].as_str() == pane
            {
                return true;
            }
            let worktree = if item["worktreeRemoved"] == true {
                None
            } else {
                item["worktree"]["path"].as_str()
            };
            matches!((cwd, worktree), (Some(c), Some(w)) if same_tree(w, c))
        })
        .cloned()
        .collect()
}

/// `findItem`: `#12`, `12` or an id; the caller's own items first, then every board.
///
/// # Errors
/// Node's reason when no item, or more than one, matches.
pub fn find_item(
    reference: &str,
    caller: &Map<String, Value>,
    items: &[Value],
) -> Result<Value, String> {
    let trimmed = reference.trim();
    let wanted = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let matches = |item: &&Value| {
        item["id"].as_str() == Some(wanted)
            || sequence_text(&item["sequence"]).as_deref() == Some(wanted)
    };
    let own: Vec<Value> = items_for(caller, items)
        .iter()
        .filter(matches)
        .cloned()
        .collect();
    let found: Vec<Value> = if own.is_empty() {
        items.iter().filter(matches).cloned().collect()
    } else {
        own
    };
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!("Không có việc {reference} trên bảng.")),
        many => {
            let folders: Vec<&str> = many
                .iter()
                .map(|i| i["folder"].as_str().unwrap_or_default())
                .collect();
            Err(format!(
                "Việc {reference} có ở nhiều thư mục ({}): dùng mã việc (id) thay cho số.",
                folders.join(", ")
            ))
        }
    }
}

/// `String(item.sequence)`.
fn sequence_text(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// A route's answer: the HTTP status and its JSON body.
pub type Answer = (u16, Value);

/// The agent API of one board.
#[derive(Debug)]
pub struct AgentApi {
    company: Arc<Company>,
}

/// One open folder's work item board.
struct Board {
    path: String,
    dir: String,
    message: Value,
}

impl AgentApi {
    /// The API over the board's company core.
    #[must_use]
    pub fn new(company: Arc<Company>) -> Self {
        Self { company }
    }

    /// `agentFolders`: the boards of the open folders whose work items run.
    fn boards(&self) -> Vec<Board> {
        self.company
            .registry
            .open_folders()
            .iter()
            .filter_map(|folder| {
                let message = self
                    .company
                    .work
                    .views(folder)
                    .into_iter()
                    .find(|m| m["type"] == "companyWorkItems")?;
                Some(Board {
                    path: folder.path.clone(),
                    dir: folder.namespace_dir(),
                    message,
                })
            })
            .collect()
    }

    fn items(boards: &[Board]) -> Vec<Value> {
        boards
            .iter()
            .flat_map(|board| tagged(&board.message["items"], &board.path))
            .collect()
    }

    /// `agentSessions`: the Project tree's live sessions, without the ended ones.
    async fn sessions(&self) -> Result<Vec<Value>, String> {
        let params = json!({ "replica": self.company.families.fresh() });
        let answer = self
            .company
            .services
            .call("projects.sessionNodes", params, CALL_DEADLINE)
            .await
            .map_err(|e| e.to_string())?;
        let nodes = answer["nodes"].as_array().cloned().unwrap_or_default();
        Ok(session_rows(&nodes)
            .into_iter()
            .filter(|row| row["state"] != "ended")
            .collect())
    }

    async fn fleet(&self, method: &str, fallback: Value) -> Value {
        self.company
            .services
            .call(method, Value::Null, CALL_DEADLINE)
            .await
            .unwrap_or(fallback)
    }

    /// `GET /api/agent/status`.
    pub async fn status(&self, query: &Map<String, Value>) -> Answer {
        let caller = caller_of(query);
        let sessions = match self.sessions().await {
            Ok(sessions) => sessions,
            Err(message) => return internal_error(&message),
        };
        let pane = caller.get("paneId").and_then(Value::as_str);
        let cwd = caller.get("cwd").and_then(Value::as_str);
        let you = sessions
            .iter()
            .find(|s| pane.is_some() && s["paneId"].as_str() == pane)
            .or_else(|| {
                sessions.iter().find(|s| {
                    cwd.is_some_and(|c| {
                        path_key(s["cwd"].as_str().unwrap_or_default()) == path_key(c)
                    })
                })
            })
            .cloned();
        let boards = self.boards();
        let (risks, collisions) = tokio::join!(
            self.fleet("fleet.guardRiskCounts", json!({ "red": 0, "yellow": 0 })),
            self.fleet("fleet.branchCollisions", empty_analysis()),
        );
        let items = Self::items(&boards);
        let open: Vec<&Value> = items
            .iter()
            .filter(|i| OPEN.iter().any(|s| i["status"] == *s))
            .collect();
        let undelivered: Vec<&Value> = items
            .iter()
            .filter(|i| {
                i["status"] == "done"
                    && i["delivery"].is_object()
                    && i["delivery"]["stage"] != "main"
            })
            .collect();
        let cloud_issues: Vec<Value> = boards
            .iter()
            .flat_map(|b| tagged(&b.message["cloudIssues"], &b.path))
            .collect();
        let mut answer = json!({ "caller": caller });
        if let Some(you) = you {
            answer["you"] = you;
        }
        answer["sessions"] = json!(sessions);
        answer["workItems"] = json!(open);
        answer["undelivered"] = json!(undelivered);
        answer["cloudIssues"] = json!(cloud_issues);
        answer["guardRiskCounts"] = risks;
        answer["branchCollisions"] = collisions;
        (200, answer)
    }

    /// `GET /api/agent/task`.
    #[must_use]
    pub fn task(&self, query: &Map<String, Value>) -> Value {
        let caller = caller_of(query);
        let items = items_for(&caller, &Self::items(&self.boards()));
        json!({ "caller": caller, "items": items })
    }

    /// `POST /api/agent/report`.
    pub async fn report(&self, body: &Map<String, Value>) -> Answer {
        let caller = caller_of(body);
        let reference = body.get("item").and_then(Value::as_str).unwrap_or_default();
        let text = body
            .get("text")
            .and_then(Value::as_str)
            .map_or("", str::trim);
        if reference.is_empty() || text.is_empty() {
            return (400, json!({ "error": "Cần số việc và nội dung báo cáo." }));
        }
        // JS length counts UTF-16 units.
        if text.encode_utf16().count() > NOTE_MAX_CHARS {
            return (
                400,
                json!({ "error": format!("Báo cáo dài quá {NOTE_MAX_CHARS} ký tự.") }),
            );
        }
        let boards = self.boards();
        let item = match find_item(reference, &caller, &Self::items(&boards)) {
            Ok(item) => item,
            Err(reason) => return (404, json!({ "error": reason })),
        };
        let Some(board) = boards
            .iter()
            .find(|b| item["folder"].as_str() == Some(b.path.as_str()))
        else {
            return (
                404,
                json!({ "error": format!("Không có việc {reference} trên bảng.") }),
            );
        };
        match self.note(&board.dir, &item, text).await {
            Ok(()) => (
                200,
                json!({ "ok": true, "item": item["sequence"], "folder": item["folder"] }),
            ),
            Err(message) => internal_error(&message),
        }
    }

    /// `service.note` with the folder's replica; the answer's state is applied.
    async fn note(&self, dir: &str, item: &Value, text: &str) -> Result<(), String> {
        let request_id = crate::discovery::random_uuid().map_err(|e| e.to_string())?;
        let command = json!({ "requestId": request_id, "id": item["id"], "text": text });
        let params = json!({ "namespaceDir": dir, "args": [command], "replica": self.company.work.replica(dir) });
        let answer = self
            .company
            .services
            .call("workItems.note", params, CALL_DEADLINE)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(state) = answer.get("state").filter(|s| s.is_object()) {
            self.company.work.apply_items(dir, state);
        }
        Ok(())
    }
}

/// Fastify's reply to a handler that threw (a slice call failed).
fn internal_error(message: &str) -> Answer {
    (
        500,
        json!({ "statusCode": 500, "error": "Internal Server Error", "message": message }),
    )
}

/// The objects of `list` with `folder` set.
fn tagged(list: &Value, folder: &str) -> Vec<Value> {
    list.as_array().map_or_else(Vec::new, |items| {
        items
            .iter()
            .map(|item| {
                let mut item = item.clone();
                if let Some(object) = item.as_object_mut() {
                    object.insert("folder".to_owned(), json!(folder));
                }
                item
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caller(value: &Value) -> Map<String, Value> {
        caller_of(value.as_object().expect("object"))
    }

    #[test]
    fn the_caller_is_its_trimmed_non_empty_fields() {
        assert_eq!(
            Value::Object(caller(&json!({ "pane": " w1:p1 ", "cwd": "" }))),
            json!({ "paneId": "w1:p1" })
        );
        assert_eq!(
            Value::Object(caller_of(&query_fields(Some("pane=a&pane=b&cwd=C%3A%2Fw")))),
            json!({ "cwd": "C:/w" })
        );
    }

    #[test]
    fn session_rows_name_their_folder_and_keep_only_known_fields() {
        let nodes = vec![
            json!({ "id": "f", "kind": "folder", "name": "w", "path": "C:/w" }),
            json!({ "id": "r", "kind": "repo", "parentId": "f", "name": "repo" }),
            json!({ "id": "s", "kind": "session", "parentId": "r", "name": "n", "title": "", "engine": "omp", "state": "idle", "path": "C:/w/r", "herdrPaneId": "w1:p1", "secret": 1 }),
        ];
        assert_eq!(
            session_rows(&nodes),
            [
                json!({ "folder": "C:/w", "agent": "omp", "state": "idle", "title": "n", "cwd": "C:/w/r", "paneId": "w1:p1" })
            ]
        );
    }

    #[test]
    fn an_item_is_found_among_the_callers_own_first() {
        let items = vec![
            json!({ "id": "a", "sequence": 1, "folder": "C:/one", "assignee": { "kind": "herdr", "paneId": "w1:p1" } }),
            json!({ "id": "b", "sequence": 1, "folder": "C:/two", "assignee": { "kind": "none" }, "worktree": { "path": "C:\\two\\wt" } }),
        ];
        assert_eq!(
            find_item("#1", &caller(&json!({ "pane": "w1:p1" })), &items).map(|i| i["id"].clone()),
            Ok(json!("a"))
        );
        assert_eq!(
            find_item("1", &caller(&json!({ "cwd": "c:/TWO/wt/src" })), &items)
                .map(|i| i["id"].clone()),
            Ok(json!("b"))
        );
        assert_eq!(
            find_item("1", &Map::new(), &items),
            Err(
                "Việc 1 có ở nhiều thư mục (C:/one, C:/two): dùng mã việc (id) thay cho số."
                    .to_owned()
            )
        );
        assert_eq!(
            find_item("#9", &Map::new(), &items),
            Err("Không có việc #9 trên bảng.".to_owned())
        );
        assert_eq!(
            find_item("b", &Map::new(), &items).map(|i| i["folder"].clone()),
            Ok(json!("C:/two"))
        );
    }
}
