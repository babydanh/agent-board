//! The judge and squad-leader turns the work items and squad slices ask the board for
//! (`workItems.judge`, `squad.leader`; Node's `createEngineRunner` over the runners slice's
//! `ompLeader`/`claudeTurn`/`agyTurn` in `workspaceCompanyHost.ts`).
//!
//! Scope: one [`Turns`] per board process; a running turn is kept by the key the slice
//! sent (per folder and turn) until it ends, so a cancel finds it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pa_domain::company::state::CompanyModelResolution;
use pa_domain::company::work_items::judge::judge_reply_schema_json;
use pa_protocol::messages::CompanyRole;
use pa_rpc::RpcError;
use serde_json::{Value, json};

use crate::company::services::Services;

/// `JSON.stringify(SQUAD_LEADER_REPLY_SCHEMA)` (`server/src/company/squad/squadLeaderSchema.ts`).
pub const SQUAD_LEADER_REPLY_SCHEMA: &str = r##"{"$schema":"http://json-schema.org/draft-07/schema#","type":"object","additionalProperties":false,"required":["assignments","note","done"],"properties":{"assignments":{"type":"array","maxItems":8,"items":{"type":"object","additionalProperties":false,"required":["text"],"properties":{"assignee":{"type":"string","description":"An id listed under Team, \"auto\" (the scheduler picks a free agent), \"new-session\" (a fresh omp chat), or \"claude\" (a Claude Code run). Omitted means \"auto\"."},"text":{"type":"string","pattern":"\\S","description":"The prompt the assignee will run."},"reason":{"type":"string","description":"One short sentence."},"priority":{"type":"integer","minimum":0,"maximum":3,"description":"0 is most urgent, 3 is least. Omitted means 2."},"acceptance":{"type":"string","maxLength":1000,"description":"What done means for this row."},"dependsOn":{"type":"array","maxItems":10,"description":"0-based positions of other rows in this reply, or \"#n\" of an open work item the reply was shown.","items":{"anyOf":[{"type":"integer","minimum":0},{"type":"string","pattern":"^#[1-9]\\d*$"}]}},"repo":{"type":"string","description":"One of the paths under Repos. Omitted means the folder root."},"role":{"type":"string","enum":["advisor","worker","qa","judge","chat"],"description":"Omitted means no role."},"agent":{"type":"string","description":"One name under Agents. Omitted means the default worker."},"areas":{"type":"array","maxItems":8,"description":"Lowercase code areas the row edits, such as web:src/app.","items":{"type":"string"}}}}},"note":{"type":"string","description":"One short sentence for the user, in the language of the request."},"done":{"type":"boolean","description":"True only when the request is complete. Then assignments is []."}}}"##;

/// `SQUAD_LEADER_THINKING`.
const SQUAD_LEADER_THINKING: &str = "high";
/// `ENGINE_ORDER` of `claudeTurnRunner.ts`.
const ENGINE_ORDER: [&str; 3] = ["omp", "claude", "agy"];

/// Which turn: the folder's judge or its squad leader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// `Giám khảo`: role judge, `engineJudge`, `claudeModelJudge`.
    Judge,
    /// The squad leader: role chat (capped effort), `engineLeader`, `claudeModelLeader`.
    Leader,
}

/// `capSquadLeaderThinking`.
fn cap_leader_thinking(thinking: &str) -> Option<String> {
    match thinking {
        "" => None,
        "xhigh" | "max" => Some(SQUAD_LEADER_THINKING.to_owned()),
        other => Some(other.to_owned()),
    }
}

/// The engines a turn tries, the settings' first.
#[must_use]
pub fn engine_order(first: &str) -> Vec<&'static str> {
    let mut order: Vec<&'static str> = ENGINE_ORDER
        .iter()
        .copied()
        .filter(|e| *e == first)
        .collect();
    order.extend(ENGINE_ORDER.iter().copied().filter(|e| *e != first));
    order
}

/// The `runners.turn` params of one engine (`turnStub` of `rust/runners.ts`).
#[must_use]
pub fn turn_params(who: Who, engine: &str, input: &TurnInput<'_>, id: &str) -> Value {
    let mut params = json!({ "id": id, "kind": engine, "cwd": input.cwd, "prompt": input.prompt });
    let label = match (who, engine) {
        (Who::Judge, _) => Some("Giám khảo"),
        (Who::Leader, "omp") => None,
        (Who::Leader, _) => Some("Trưởng đội"),
    };
    if let Some(label) = label {
        params["label"] = json!(label);
    }
    if input.live {
        params["live"] = json!(true);
    }
    match engine {
        "omp" => {
            let role = if who == Who::Judge {
                CompanyRole::Judge
            } else {
                CompanyRole::Chat
            };
            let assignment = input.models.assignment(role);
            let model = assignment.map_or("", |a| a.model.as_str());
            let thinking = assignment.map_or("", |a| a.thinking.as_str());
            let thinking = if who == Who::Judge {
                (!thinking.is_empty()).then(|| thinking.to_owned())
            } else {
                cap_leader_thinking(thinking)
            };
            params["command"] = input.command.clone();
            params["model"] = json!(model);
            if let Some(thinking) = thinking {
                params["thinking"] = json!(thinking);
            }
        }
        "claude" => {
            let key = if who == Who::Judge {
                "claudeModelJudge"
            } else {
                "claudeModelLeader"
            };
            params["model"] = input.settings[key].clone();
            params["schema"] = json!(schema(who));
        }
        _ => params["schema"] = json!(schema(who)),
    }
    params
}

fn schema(who: Who) -> String {
    match who {
        Who::Judge => judge_reply_schema_json(),
        Who::Leader => SQUAD_LEADER_REPLY_SCHEMA.to_owned(),
    }
}

/// What one turn needs from the board.
pub struct TurnInput<'a> {
    /// The folder root.
    pub cwd: &'a str,
    /// The prompt the slice built.
    pub prompt: &'a str,
    /// The folder's squad settings now.
    pub settings: &'a Value,
    /// The host's model roles.
    pub models: &'a CompanyModelResolution,
    /// The OMP command `{file, args}`.
    pub command: Value,
    /// Stream live lines (`runners.turnLive`).
    pub live: bool,
}

/// A cancel that lands before its turn starts is kept this long (the turn first reads the
/// model roles, which can take the `omp models` deadline).
const EARLY_CANCEL_TTL: Duration = Duration::from_secs(600);

struct Running {
    /// The runners turn id now running for this key.
    turn: Option<String>,
    cancelled: bool,
    since: std::time::Instant,
}

impl Default for Running {
    fn default() -> Self {
        Self {
            turn: None,
            cancelled: false,
            since: std::time::Instant::now(),
        }
    }
}

/// Node's `AbortController.abort()` error.
fn aborted() -> RpcError {
    RpcError::service("AbortError", None, "This operation was aborted")
}

/// The turns running for the slices.
#[derive(Default)]
pub struct Turns {
    running: Mutex<HashMap<String, Running>>,
}

impl std::fmt::Debug for Turns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Turns").finish_non_exhaustive()
    }
}

impl Turns {
    fn with<R>(&self, f: impl FnOnce(&mut HashMap<String, Running>) -> R) -> R {
        f(&mut self.running.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Runs one turn under `key`, trying each engine as Node's `createEngineRunner` does;
    /// `on_turn` hears the runners id of each attempt (for live lines).
    ///
    /// # Errors
    /// The last engine's error; a cancelled turn stops at the first failure.
    pub async fn run(
        &self,
        services: &Services,
        key: &str,
        who: Who,
        input: &TurnInput<'_>,
        on_turn: &(dyn Fn(&str) + Send + Sync),
    ) -> Result<String, RpcError> {
        // Keeps a cancel that came first (Node registers the turn before any await).
        self.with(|running| {
            running.entry(key.to_owned()).or_default().since = std::time::Instant::now();
        });
        let first_key = if who == Who::Judge {
            "engineJudge"
        } else {
            "engineLeader"
        };
        let first = input.settings[first_key].as_str().unwrap_or("omp");
        let mut last = aborted();
        for engine in engine_order(first) {
            let id =
                crate::discovery::random_uuid().map_err(|e| RpcError::Protocol(e.to_string()))?;
            let cancelled = self.with(|running| {
                let entry = running.entry(key.to_owned()).or_default();
                entry.turn = Some(id.clone());
                entry.cancelled
            });
            if cancelled {
                break;
            }
            on_turn(&id);
            let params = turn_params(who, engine, input, &id);
            // No deadline in Node; a day bounds a turn the runners never answer.
            match services
                .call("runners.turn", params, Duration::from_hours(24))
                .await
            {
                Ok(reply) => {
                    self.with(|running| running.remove(key));
                    return Ok(reply["text"].as_str().unwrap_or("").to_owned());
                }
                Err(error) => last = error,
            }
            if self.with(|running| running.get(key).is_some_and(|r| r.cancelled)) {
                break;
            }
        }
        self.with(|running| running.remove(key));
        Err(last)
    }

    /// The folder at `dir` closed: its cancels that found no turn go with it.
    pub fn forget_folder(&self, dir: &str) {
        let prefix = format!("{dir}\u{0}");
        self.with(|running| {
            running.retain(|key, r| r.turn.is_some() || !key.starts_with(&prefix));
        });
    }

    /// Stops the turn running under `key` (`judgeCancel`/`leaderCancel`); a turn that has
    /// not started yet finds the cancel when it does.
    pub fn cancel(self: &Arc<Self>, services: &Arc<Services>, key: &str) {
        let turn = self.with(|running| {
            running.retain(|_, r| r.turn.is_some() || r.since.elapsed() < EARLY_CANCEL_TTL);
            let entry = running.entry(key.to_owned()).or_default();
            entry.cancelled = true;
            entry.turn.clone()
        });
        if let Some(id) = turn {
            let services = Arc::clone(services);
            tokio::spawn(async move {
                let _ = services
                    .call(
                        "runners.cancel",
                        json!({ "id": id }),
                        Duration::from_secs(10),
                    )
                    .await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use pa_domain::company::state::resolve_company_model_roles;

    use super::*;

    #[test]
    fn the_settings_engine_goes_first() {
        assert_eq!(engine_order("claude"), vec!["claude", "omp", "agy"]);
        assert_eq!(engine_order("omp"), vec!["omp", "claude", "agy"]);
    }

    #[test]
    fn a_leader_omp_turn_caps_its_effort_and_has_no_label() {
        let models = resolve_company_model_roles(None);
        let settings = json!({ "claudeModelLeader": "opus" });
        let input = TurnInput {
            cwd: "C:/w",
            prompt: "p",
            settings: &settings,
            models: &models,
            command: json!({ "file": "omp", "args": [] }),
            live: true,
        };
        let omp = turn_params(Who::Leader, "omp", &input, "t1");
        assert!(omp.get("label").is_none());
        assert_eq!(omp["live"], true);
        assert_eq!(
            omp["thinking"],
            json!(cap_leader_thinking(
                &models.assignment(CompanyRole::Chat).expect("chat").thinking
            ))
        );
        let claude = turn_params(Who::Leader, "claude", &input, "t2");
        assert_eq!(
            (claude["label"].clone(), claude["model"].clone()),
            (json!("Trưởng đội"), json!("opus"))
        );
        let parsed: Value =
            serde_json::from_str(claude["schema"].as_str().expect("schema")).expect("json");
        assert_eq!(parsed["required"], json!(["assignments", "note", "done"]));
    }

    /// TC-TURN-CANCEL-01: a cancel that lands before the turn starts still stops it.
    #[tokio::test]
    async fn a_cancel_before_the_turn_starts_stops_it() {
        let services = Arc::new(
            Services::start(
                "",
                &pa_services::Settings::default(),
                pa_rpc::Registry::new(),
            )
            .await
            .expect("loopback"),
        );
        let turns = Arc::new(Turns::default());
        turns.cancel(&services, "dir\u{0}j1");
        let models = resolve_company_model_roles(None);
        let settings = json!({});
        let input = TurnInput {
            cwd: "C:/w",
            prompt: "p",
            settings: &settings,
            models: &models,
            command: json!({ "file": "omp", "args": [] }),
            live: false,
        };
        let error = turns
            .run(&services, "dir\u{0}j1", Who::Judge, &input, &|_| {})
            .await
            .expect_err("cancelled");
        assert!(
            matches!(&error, RpcError::Service { class, .. } if class == "AbortError"),
            "{error:?}"
        );
        assert!(turns.with(|running| running.is_empty()));
    }

    /// TC-TURN-CANCEL-02: a closed folder's early cancels do not stop the turn with the same
    /// key after it reopens (the slices count `judge-N` again from 1).
    #[tokio::test]
    async fn a_closed_folder_drops_its_early_cancels() {
        let services = Arc::new(
            Services::start(
                "",
                &pa_services::Settings::default(),
                pa_rpc::Registry::new(),
            )
            .await
            .expect("loopback"),
        );
        let turns = Arc::new(Turns::default());
        turns.cancel(&services, "dir\u{0}judge-1");
        turns.cancel(&services, "other\u{0}judge-1");
        turns.forget_folder("dir");
        assert_eq!(
            turns.with(|running| running.keys().cloned().collect::<Vec<_>>()),
            vec!["other\u{0}judge-1".to_owned()]
        );
    }

    #[test]
    fn leader_effort_is_capped_like_node() {
        assert_eq!(cap_leader_thinking("max").as_deref(), Some("high"));
        assert_eq!(cap_leader_thinking("low").as_deref(), Some("low"));
        assert_eq!(cap_leader_thinking(""), None);
    }
}
