//! What a folder's company runtime does on its own (`companyRuntime.ts`): the first dispatch
//! pass seeds the verification profiles the workspace offers, and every 15 s the pool is asked
//! which idle runs may park.
//!
//! Scope: per open folder; the sweep task holds a weak handle and ends when the folder closes.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pa_domain::company::pool::{
    DEFAULT_POOL_LIMITS, ParkDecision, SessionPool, is_squad_workstream,
};
use pa_protocol::messages::{
    CompanySession, CompanySessionLogEntryKind, CompanySessionStatus, Question, QuestionStatus,
};
use serde_json::{Map, Value};

use crate::company::coordinator as co;
use crate::company::folder::Folder;
use crate::company::runs::Run;
use crate::company::verify_discovery::discover;

/// `PARK_SWEEP_MS`.
pub const PARK_SWEEP: Duration = Duration::from_secs(15);

/// `seedVerificationProfiles`: only while the folder has none, from what its workspace offers.
pub async fn seed_verification_profiles(folder: &Folder) {
    if !folder
        .store()
        .state()
        .settings
        .verification_profiles
        .is_empty()
    {
        return;
    }
    let root = std::path::PathBuf::from(&folder.path);
    let Ok(found) = tokio::task::spawn_blocking(move || discover(&root)).await else {
        return;
    };
    if found.profiles.is_empty() {
        return;
    }
    let _turn = folder.coordinator.turn().await;
    let mut settings = co::to_json(&folder.store().state().settings);
    if settings["verificationProfiles"]
        .as_object()
        .is_some_and(|p| !p.is_empty())
    {
        return;
    }
    let profiles: Map<String, Value> = found
        .profiles
        .into_iter()
        .map(|p| (p["id"].as_str().unwrap_or_default().to_owned(), p))
        .collect();
    settings["verificationProfiles"] = Value::Object(profiles);
    let committed =
        co::put("settings", "settings", settings).and_then(|c| co::commit(folder, vec![c]));
    if let Err(error) = committed {
        eprintln!(
            "[Pixel Agents] verification profiles of {} not seeded: {}",
            folder.path, error.code
        );
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

/// `parkRun`: the pool decides; a parked run's process stops and the session is recorded
/// parked. Under the queue, so a turn handed over meanwhile keeps its run. Whether it parked.
async fn park_run(folder: &Folder, session: &CompanySession, run: &Arc<Run>) -> bool {
    let _turn = folder.coordinator.turn().await;
    if run.busy() || folder.runs.live(&run.session_id, run.run_epoch).is_none() {
        return false;
    }
    let decision = {
        let store = folder.store();
        let state = store.state();
        let mut pool = SessionPool::new(DEFAULT_POOL_LIMITS);
        for known in state.sessions.values() {
            pool.upsert(known.clone());
        }
        let pending: Vec<Question> = state
            .questions
            .values()
            .filter(|q| q.status == QuestionStatus::Pending)
            .cloned()
            .collect();
        pool.plan_park(&session.id, &pending, &folder.runs.viewed(folder), now_ms())
    };
    if !matches!(decision, ParkDecision::Park) {
        return false;
    }
    folder.runs.stop(folder, run).await;
    let current = folder.store().state().sessions.get(&session.id).cloned();
    if let Some(mut parked) = current {
        parked.status = CompanySessionStatus::Parked;
        parked.last_used_at = co::now();
        let committed = co::put("session", &session.id, co::to_json(&parked))
            .and_then(|c| co::commit(folder, vec![c]));
        if let Err(error) = committed {
            eprintln!(
                "[Pixel Agents] parking {} not recorded: {}",
                session.code, error.code
            );
        }
    }
    folder.runs.log_entry(
        folder,
        &session.id,
        session.run_epoch,
        CompanySessionLogEntryKind::State,
        "Phiên đã đậu sau thời gian rảnh.",
    );
    true
}

/// `parkSquadSession` (`companyRuntime.ts:3545-3555`): parks one live squad session the squad
/// no longer needs, when the pool agrees; false for any other session.
pub async fn park_squad_session(folder: &Folder, session_id: &str) -> bool {
    let session = folder.store().state().sessions.get(session_id).cloned();
    let (Some(session), Some(run)) = (session, folder.runs.of(session_id)) else {
        return false;
    };
    if !is_squad_workstream(&session.workstream_id) || run.busy() {
        return false;
    }
    park_run(folder, &session, &run).await
}

/// `parkIdleSessions`: offers every quiet live run but a squad's (the squad parks its own).
pub async fn park_idle_sessions(folder: &Folder) {
    let sessions: Vec<CompanySession> = folder.store().state().sessions.values().cloned().collect();
    for session in sessions {
        if is_squad_workstream(&session.workstream_id) {
            continue;
        }
        let Some(run) = folder.runs.of(&session.id) else {
            continue;
        };
        if run.busy() {
            continue;
        }
        park_run(folder, &session, &run).await;
    }
}

/// Starts the folder's park sweep: every `every` until the folder closes.
pub fn start_park_sweep(folder: &Arc<Folder>, every: Duration) {
    let weak = Arc::downgrade(folder);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(every).await;
            let Some(folder) = weak.upgrade() else { break };
            if folder.runs.is_closed() {
                break;
            }
            park_idle_sessions(&folder).await;
        }
    });
}
