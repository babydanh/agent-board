//! `handleFleetMessage` (fleet/handler.ts): one fleet command, its replies sent through
//! [`Replies`]. The read-only refusal stays in the Node stub, which knows the socket's rights.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::cleanup;
use super::consts::{
    CLEANUP_MAX_JUNK, CLEANUP_MAX_STAGING, COMMAND_PATH_MAX, COMMAND_VERBS, REASON_BAD_INPUT,
    REASON_COMMAND_FAILED, REASON_HUB_FALLBACK, REASON_NO_TERMINAL, REASON_NOT_REPORTED,
    REASON_UNAVAILABLE, STALE_AFTER_MS, is_command_branch, is_machine,
};
use super::error::{FleetError, Refusal, command_failure, failure};
use super::snapshot::{build_snapshot, items, number, split_local_reporters, text};
use super::{Shared, Terminals};
use crate::library::jsre::trim_js;

const FALLBACK_REQUEST_ID: &str = "00000000-0000-4000-8000-000000000000";
const LEDGER_WAIT: Duration = Duration::from_secs(5);

/// `FLEET_TYPES`.
pub(crate) const FLEET_TYPES: [&str; 16] = [
    "fleetRequest",
    "fleetTerminalOpen",
    "fleetTaskCreate",
    "fleetTaskClean",
    "fleetMachineWake",
    "fleetLavishOpen",
    "fleetLavishDelete",
    "fleetSessionRestart",
    "fleetDiffRequest",
    "fleetHistoryRequest",
    "fleetCloudCommentSend",
    "fleetBranchAction",
    "fleetCommandQueue",
    "fleetCommandHistoryRequest",
    "fleetCleanupPlanRequest",
    "fleetCleanupStart",
];

/// Where one request's replies go: `send(message, final)`.
pub(crate) trait Replies: Send + Sync {
    fn send(&self, message: Value, last: bool);
}

/// What one command runs with.
pub(crate) struct Ctx<'a> {
    pub(crate) shared: &'a Arc<Shared>,
    pub(crate) generation: u64,
    pub(crate) terminal: bool,
    pub(crate) local_guard: Option<Value>,
    pub(crate) out: Arc<dyn Replies>,
}

fn result(request_id: &str, (code, reason): Refusal) -> Value {
    json!({ "type": "fleetCommandResult", "requestId": request_id, "ok": false, "code": code, "reason": reason })
}

fn success(request_id: &str) -> Value {
    json!({ "type": "fleetCommandResult", "requestId": request_id, "ok": true, "code": "success" })
}

fn arg<'a>(msg: &'a Value, key: &str) -> &'a str {
    msg.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Runs one fleet message to its last reply.
pub(crate) async fn dispatch(ctx: &Ctx<'_>, msg: &Value) {
    let request_id = msg
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or(FALLBACK_REQUEST_ID)
        .to_owned();
    let id = request_id.as_str();
    let cloud = &ctx.shared.cloud;
    let (machine, session) = (arg(msg, "machine"), arg(msg, "session"));
    let reply = |message: Value| ctx.out.send(message, true);
    let done = |outcome: Result<Value, FleetError>| {
        reply(outcome.unwrap_or_else(|error| result(id, failure(&error))));
    };
    match text(msg, "type") {
        "fleetTerminalOpen" => {
            if !ctx.terminal {
                return reply(result(id, ("unavailable", REASON_NO_TERMINAL.to_owned())));
            }
            let port = Terminals { shared: Arc::clone(ctx.shared), generation: ctx.generation };
            done(cloud.open_terminal(&port, machine, session).await.map(|terminal| json!({ "type": "fleetTerminalOpened", "requestId": id, "terminalId": terminal })));
        }
        "fleetTaskCreate" => {
            let created = cloud.create_task(machine, msg.get("repo").unwrap_or(&Value::Null), arg(msg, "slug"), arg(msg, "prompt"), msg.get("engine").unwrap_or(&Value::Null), &Value::Null, &Value::Null).await;
            done(created.map(|session| json!({ "type": "fleetTaskCreated", "requestId": id, "machine": machine, "session": session })));
        }
        "fleetTaskClean" => {
            let push = msg.get("pushFirst") == Some(&Value::Bool(true));
            done(cloud.clean_task(machine, session, push).await.map(|()| json!({ "type": "fleetTaskCleaned", "requestId": id, "machine": machine, "session": session })));
        }
        "fleetMachineWake" => done(cloud.wake_machine(machine).await.map(|()| success(id))),
        "fleetLavishDelete" => done(cloud.delete_lavish(machine, arg(msg, "key")).await.map(|()| success(id))),
        "fleetSessionRestart" => done(cloud.restart_session(machine, session).await.map(|()| success(id))),
        "fleetLavishOpen" => done(cloud.open_lavish(machine, arg(msg, "key")).await.map(|url| json!({ "type": "fleetLavishOpened", "requestId": id, "url": url }))),
        "fleetDiffRequest" => reply(read_diff(ctx, id, msg).await),
        "fleetHistoryRequest" => done(cloud.read_history(machine, session).await.map(|(text, truncated)| {
            json!({ "type": "fleetHistory", "requestId": id, "machine": machine, "session": session, "text": text, "truncated": truncated })
        })),
        "fleetCloudCommentSend" => reply(send_comment(ctx, id, msg).await),
        "fleetBranchAction" => reply(branch_action(ctx, id, msg).await),
        "fleetCommandQueue" => reply(queue_command(ctx, id, msg).await),
        "fleetCleanupPlanRequest" => reply(match cleanup::build_plan(&ctx.shared.client).await {
            Ok((staging, junk, kept)) => {
                let values = |list: Vec<cleanup::Item>| list.into_iter().map(|item| item.0).collect::<Vec<_>>();
                json!({ "type": "fleetCleanupPlan", "requestId": id, "staging": values(staging), "junk": values(junk), "kept": values(kept) })
            }
            Err(error) => result(id, command_failure(&error)),
        }),
        "fleetCleanupStart" => run_cleanup(ctx, id, msg).await,
        "fleetCommandHistoryRequest" => reply(match ctx.shared.client.history().await {
            Ok(commands) => json!({ "type": "fleetCommandHistory", "requestId": id, "commands": commands }),
            Err(error) => result(id, command_failure(&error)),
        }),
        _ => fleet_request(ctx, id).await,
    }
}

async fn read_diff(ctx: &Ctx<'_>, id: &str, msg: &Value) -> Value {
    let (machine, path) = (arg(msg, "machine"), arg(msg, "path"));
    let response = match ctx.shared.client.fetch_fleet().await {
        Ok(response) => response,
        Err(error) => return result(id, failure(&error)),
    };
    let reported = items(&response, "machines").iter().any(|entry| {
        text(entry, "agent_id") == machine
            && items(entry, "repos")
                .iter()
                .any(|repo| repo.get("path").and_then(Value::as_str) == Some(path))
    });
    if !reported {
        return result(id, ("failed", REASON_NOT_REPORTED.to_owned()));
    }
    match ctx.shared.cloud.read_diff(machine, path).await {
        Ok((text, truncated)) => {
            json!({ "type": "fleetDiff", "requestId": id, "machine": machine, "path": path, "text": text, "truncated": truncated })
        }
        Err(error) => result(id, failure(&error)),
    }
}

async fn send_comment(ctx: &Ctx<'_>, id: &str, msg: &Value) -> Value {
    let (machine, path, branch, session) = (
        arg(msg, "machine"),
        arg(msg, "path"),
        arg(msg, "branch"),
        arg(msg, "session"),
    );
    let (file, line, snippet, content) = (
        msg.get("file").and_then(Value::as_str),
        msg.get("line").and_then(Value::as_f64),
        msg.get("snippet").and_then(Value::as_str),
        msg.get("content").and_then(Value::as_str),
    );
    let (Some(file), Some(line), Some(snippet), Some(content)) = (file, line, snippet, content)
    else {
        return result(id, ("failed", REASON_BAD_INPUT.to_owned()));
    };
    if machine.is_empty() || path.is_empty() || branch.is_empty() || session.is_empty() {
        return result(id, ("failed", REASON_BAD_INPUT.to_owned()));
    }
    let response = match ctx.shared.client.fetch_fleet().await {
        Ok(response) => response,
        Err(error) => return result(id, failure(&error)),
    };
    let report = items(&response, "machines")
        .into_iter()
        .find(|entry| text(entry, "agent_id") == machine);
    let fresh = report.as_ref().is_some_and(|report| {
        number(&response, "now") - number(report, "received_at") <= STALE_AFTER_MS
    });
    let repo = report.as_ref().is_some_and(|report| {
        items(report, "repos")
            .iter()
            .any(|repo| text(repo, "path") == path && text(repo, "branch") == branch)
    });
    let prefix = format!("{path}/");
    let reported = report.as_ref().is_some_and(|report| {
        items(report, "tmux").iter().any(|entry| {
            let cwd = entry.get("cwd").and_then(Value::as_str);
            text(entry, "name") == session
                && text(entry, "branch") == branch
                && cwd.is_some_and(|cwd| cwd == path || cwd.starts_with(&prefix))
        })
    });
    if !fresh || !repo || !reported {
        return result(id, ("failed", REASON_NOT_REPORTED.to_owned()));
    }
    match ctx
        .shared
        .cloud
        .send_diff_comment(machine, session, file, line, snippet, content)
        .await
    {
        Ok(()) => success(id),
        Err(error) => result(id, failure(&error)),
    }
}

async fn branch_action(ctx: &Ctx<'_>, id: &str, msg: &Value) -> Value {
    let action = msg
        .get("action")
        .and_then(Value::as_str)
        .filter(|action| ["push", "create-draft", "ready", "delete-remote"].contains(action));
    let (checkout, branch) = (arg(msg, "checkout"), arg(msg, "branch"));
    let units = |text: &str| text.encode_utf16().count();
    let Some(action) = action.filter(|_| {
        !checkout.is_empty()
            && units(checkout) <= 2000
            && !branch.is_empty()
            && units(branch) <= 255
    }) else {
        return result(id, ("failed", REASON_BAD_INPUT.to_owned()));
    };
    if ctx.shared.ledger.is_none() {
        return result(
            id,
            (
                "unavailable",
                "Dữ liệu nhánh cục bộ chưa khả dụng.".to_owned(),
            ),
        );
    }
    let Some(view) = ctx.shared.ledger_view_whole().await else {
        return result(id, ("failed", REASON_COMMAND_FAILED.to_owned()));
    };
    let reported = items(&view, "repos").iter().any(|repo| {
        items(repo, "worktrees").iter().any(|worktree| {
            worktree.get("path").and_then(Value::as_str) == Some(checkout)
                && worktree.get("branch").and_then(Value::as_str) == Some(branch)
        })
    });
    if !reported {
        return result(
            id,
            (
                "failed",
                "Checkout không nằm trong danh sách nhánh cục bộ.".to_owned(),
            ),
        );
    }
    match super::branch_pr::branch_action(action, checkout, branch).await {
        Ok(()) => success(id),
        Err(reason) => result(id, ("failed", reason.to_owned())),
    }
}

async fn queue_command(ctx: &Ctx<'_>, id: &str, msg: &Value) -> Value {
    let verb = msg
        .get("verb")
        .and_then(Value::as_str)
        .filter(|verb| COMMAND_VERBS.contains(verb));
    let machine = arg(msg, "machine");
    let path_ok = match msg.get("path") {
        None => true,
        Some(Value::String(path)) => {
            !path.is_empty() && path.encode_utf16().count() <= COMMAND_PATH_MAX
        }
        Some(_) => false,
    };
    let branch_ok = match msg.get("branch") {
        None => true,
        Some(Value::String(branch)) => is_command_branch(branch),
        Some(_) => false,
    };
    let Some(verb) = verb.filter(|_| is_machine(machine) && path_ok && branch_ok) else {
        return result(id, ("failed", REASON_BAD_INPUT.to_owned()));
    };
    let mut args = json!({});
    for key in ["path", "branch"] {
        if let Some(value) = msg.get(key).filter(|value| value.is_string()) {
            args[key] = value.clone();
        }
    }
    match ctx
        .shared
        .client
        .queue(&json!({ "target": machine, "verb": verb, "args": args }))
        .await
    {
        Ok(_) => success(id),
        Err(error) => result(id, command_failure(&error)),
    }
}

/// `readCleanupPicks`: exactly `[{ machine, path, branch? }]` within the limits, or `None`.
fn picks(value: Option<&Value>, max: usize, with_branch: bool) -> Option<Vec<Value>> {
    let list = value?.as_array().filter(|list| list.len() <= max)?;
    list.iter()
        .map(|entry| {
            let entry = entry.as_object()?;
            let machine = entry
                .get("machine")?
                .as_str()
                .filter(|machine| is_machine(machine))?;
            let path = entry.get("path")?.as_str().filter(|path| {
                !path.is_empty() && path.encode_utf16().count() <= COMMAND_PATH_MAX
            })?;
            if !with_branch {
                return Some(json!({ "machine": machine, "path": path }));
            }
            let branch = entry
                .get("branch")?
                .as_str()
                .filter(|branch| is_command_branch(branch))?;
            Some(json!({ "machine": machine, "path": path, "branch": branch }))
        })
        .collect()
}

async fn run_cleanup(ctx: &Ctx<'_>, id: &str, msg: &Value) {
    let (Some(staging), Some(junk)) = (
        picks(msg.get("staging"), CLEANUP_MAX_STAGING, true),
        picks(msg.get("junk"), CLEANUP_MAX_JUNK, false),
    ) else {
        return ctx
            .out
            .send(result(id, ("failed", REASON_BAD_INPUT.to_owned())), true);
    };
    let out = Arc::clone(&ctx.out);
    let request = id.to_owned();
    let progress = move |event: Value| {
        let mut message = json!({ "type": "fleetCleanupProgress", "requestId": request });
        if let (Some(target), Some(fields)) = (message.as_object_mut(), event.as_object()) {
            target.extend(fields.clone());
        }
        out.send(message, false);
    };
    let message = match cleanup::start(&ctx.shared.client, &staging, &junk, &progress).await {
        Ok(summary) => summary.message(id),
        Err(error) => result(id, command_failure(&error)),
    };
    ctx.out.send(message, true);
}

/// `snapshotWithPullRequests`.
async fn snapshot_with_prs(
    ctx: &Ctx<'_>,
    id: &str,
    response: &Value,
    view: Option<&Value>,
    local_guard: Option<&Value>,
    reporters: &[Value],
) -> Value {
    let skill = read_expected_skill_version().await;
    let mut snapshot = build_snapshot(id, response, view, local_guard, skill.as_deref(), reporters);
    ctx.shared
        .watches
        .annotate(&ctx.shared.cloud, &mut snapshot);
    let (local, cloud) = super::branch_pr::collect(view, response, &ctx.shared.prs).await;
    snapshot["localBranches"] = Value::Array(local);
    if let Some(machines) = snapshot.get_mut("machines").and_then(Value::as_array_mut) {
        for machine in machines {
            let agent = text(machine, "agentId").to_owned();
            for repo in machine
                .get_mut("repos")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                let found = cloud.iter().find(|(m, path, branch, _)| {
                    *m == agent && path == text(repo, "path") && branch == text(repo, "branch")
                });
                if let Some((_, _, _, pull)) = found {
                    repo["pullRequest"] = pull.clone();
                }
            }
        }
    }
    snapshot
}

/// `readExpectedSkillVersion`: the bundle hash dong-bo-cloud.ps1 last pushed.
async fn read_expected_skill_version() -> Option<String> {
    let file = super::hub::home_dir().join(".omp").join("cloud-sync-ver");
    let text = tokio::fs::read(file).await.ok()?;
    let text = String::from_utf8_lossy(&text);
    let text = trim_js(&text);
    (text.len() == 12
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then(|| text.to_owned())
}

/// `startBranchAnalysis`: the snapshot with the analysis so far; whether a follow-up comes.
fn with_analysis(ctx: &Ctx<'_>, snapshot: &Value) -> Value {
    let analysis = ctx.shared.analysis.snapshot();
    let mut out = snapshot.clone();
    out["branchAnalyses"] = analysis
        .get("analyses")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    out["branchAnalysisPending"] = analysis
        .get("pending")
        .cloned()
        .unwrap_or(Value::Bool(false));
    out
}

async fn send_with_analysis(
    ctx: &Ctx<'_>,
    snapshot: Value,
    view: Option<Value>,
    response: Arc<Value>,
    hub_error: Option<&str>,
) {
    let (done, finished) = tokio::sync::oneshot::channel::<()>();
    let follow = ctx.shared.analysis.schedule(
        view,
        response,
        Arc::clone(&ctx.shared.cloud),
        Some(Box::new(move || {
            let _ = done.send(());
        })),
    );
    let mut first = with_analysis(ctx, &snapshot);
    if let Some(reason) = hub_error {
        first["hubError"] = Value::from(reason);
    }
    ctx.out.send(first, !follow);
    // Node's follow-up is the snapshot again with the analysis, without the hub error.
    if follow && finished.await.is_ok() {
        ctx.out.send(with_analysis(ctx, &snapshot), true);
    }
}

async fn fleet_request(ctx: &Ctx<'_>, id: &str) {
    let (fetched, view) = tokio::join!(ctx.shared.client.fetch_fleet(), ctx.shared.ledger_view());
    let local_guard = ctx.local_guard.clone();
    match fetched {
        Ok(hub_response) => {
            let (response, reporters) = split_local_reporters(&hub_response);
            let snapshot = snapshot_with_prs(
                ctx,
                id,
                &response,
                view.as_ref(),
                local_guard.as_ref(),
                &reporters,
            )
            .await;
            send_with_analysis(ctx, snapshot, view, Arc::new(response), None).await;
        }
        Err(error) => {
            let unavailable = error == FleetError::Unavailable;
            let rescued = if unavailable {
                None
            } else {
                ctx.shared.cloud.read_running_tmux().await.ok()
            };
            if local_guard.is_none() && rescued.is_none() {
                let refusal = if unavailable {
                    ("unavailable", REASON_UNAVAILABLE.to_owned())
                } else {
                    ("failed", REASON_COMMAND_FAILED.to_owned())
                };
                return ctx.out.send(result(id, refusal), true);
            }
            let hub_error = if unavailable {
                REASON_UNAVAILABLE
            } else if rescued.is_some() {
                REASON_HUB_FALLBACK
            } else {
                REASON_COMMAND_FAILED
            };
            let response = rescued.unwrap_or_else(|| {
                Arc::new(json!({ "now": super::snapshot::js_num(wall_ms()), "machines": [] }))
            });
            let snapshot =
                snapshot_with_prs(ctx, id, &response, view.as_ref(), local_guard.as_ref(), &[])
                    .await;
            send_with_analysis(ctx, snapshot, view, response, Some(hub_error)).await;
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "Date.now(): whole ms since 1970, exact in an f64"
)]
pub(crate) fn wall_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| (since.as_millis() as u64) as f64)
}

/// `getFleetGuardRiskCounts`.
pub(crate) async fn guard_risk_counts(shared: &Shared, local: Option<Value>) -> Value {
    let mut reports = vec![local];
    if let Ok(response) = shared.client.fetch_fleet().await {
        reports.extend(items(&response, "machines").iter().map(|machine| {
            machine
                .get("guard")
                .filter(|guard| !guard.is_null())
                .cloned()
        }));
    }
    let (mut red, mut yellow) = (0_u64, 0_u64);
    for risk in reports
        .iter()
        .flatten()
        .flat_map(|report| items(report, "risks"))
    {
        match text(&risk, "level") {
            "red" => red += 1,
            "yellow" => yellow += 1,
            _ => {}
        }
    }
    json!({ "red": red, "yellow": yellow })
}

/// `getFleetBranchCollisionStatus`.
pub(crate) async fn branch_collisions(shared: &Arc<Shared>) -> Value {
    let (fetched, view) = tokio::join!(shared.client.fetch_fleet(), shared.ledger_view());
    let response = fetched.unwrap_or_else(|_| {
        Arc::new(json!({ "now": super::snapshot::js_num(wall_ms()), "machines": [] }))
    });
    shared
        .analysis
        .schedule(view, response, Arc::clone(&shared.cloud), None);
    shared.analysis.snapshot()
}

pub(crate) const LEDGER_WAIT_FOR_VIEW: Duration = LEDGER_WAIT;
