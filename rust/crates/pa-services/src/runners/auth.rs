//! The Claude Code auth probe (port of `claudeAuth.ts`): `claude auth status` with argv, cached
//! for a minute and shared between concurrent callers. Only `loggedIn` and `authMethod` of the
//! answer are read; nothing else from the output is kept or logged. The cache belongs to one
//! Node generation: a new Node starts from `unknown` as a new Node process does.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use pa_domain::company::claude::cli::{AUTH_ARGS, AuthState, parse_auth_status};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::RunnersSettings;
use super::exec::{Cancel, Exec, exec};

/// How long a probe result is reused.
const TTL: Duration = Duration::from_secs(60);
/// Longest the auth command may run before it is stopped.
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
/// Largest output the auth command may produce.
const PROBE_MAX_BYTES: usize = 64 * 1024;

#[derive(Default)]
struct Cached {
    generation: u64,
    status: Option<(Value, Instant)>,
}

/// The cache and the single probe in flight.
#[derive(Default)]
pub(super) struct AuthProbe {
    cached: Mutex<Cached>,
    /// Probes finished so far.
    probes: AtomicU64,
}

impl AuthProbe {
    /// The current status for `generation`: a fresh cached one unless `force`; a probe that
    /// finishes while this check waits for the cache is shared, forced or not. A check that came
    /// before that probe started shares it too, as Node's in-flight promise is shared by a call
    /// made before the probe ran (the two RPC tasks may run in either order).
    pub(super) async fn check(
        &self,
        generation: u64,
        force: bool,
        settings: &RunnersSettings,
    ) -> Value {
        let arrived = self.probes.load(Ordering::SeqCst);
        let mut cached = self.cached.lock().await;
        let sharing = self.probes.load(Ordering::SeqCst) != arrived;
        if cached.generation != generation {
            *cached = Cached {
                generation,
                status: None,
            };
        }
        if let Some((status, at)) = &cached.status
            && (sharing || (!force && at.elapsed() < TTL))
        {
            return status.clone();
        }
        let state = probe(settings).await;
        let status = json!({
            "state": state.as_str(),
            "checkedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        });
        cached.status = Some((status.clone(), Instant::now()));
        self.probes.fetch_add(1, Ordering::SeqCst);
        status
    }
}

/// One real probe. Never fails: a probe that cannot run reads as `unknown`.
async fn probe(settings: &RunnersSettings) -> AuthState {
    let done = exec(
        Exec {
            program: settings.claude.clone(),
            args: AUTH_ARGS.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(&settings.temp_dir)),
            stdin: None,
            timeout: PROBE_TIMEOUT,
            stdout_cap: PROBE_MAX_BYTES,
            stderr_cap: PROBE_MAX_BYTES,
        },
        &Cancel::default(),
        None,
    )
    .await;
    if let Some(error) = &done.spawn_error {
        return if error.kind() == std::io::ErrorKind::NotFound {
            AuthState::Missing
        } else {
            AuthState::Unknown
        };
    }
    parse_auth_status(done.exit_code, &done.stdout)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    // TC-RUNNERS-AUTH-SHARE-02: two checks that both arrive before either starts probing (the
    // first still waits for the cache lock) share one probe, as Node's in-flight promise does.
    #[tokio::test]
    async fn a_check_queued_behind_a_probe_that_had_not_started_shares_it() {
        let probe = Arc::new(AuthProbe::default());
        let settings = Arc::new(RunnersSettings {
            claude: "pa-no-such-claude".into(),
            ..RunnersSettings::default()
        });
        let held = probe.cached.lock().await;
        let check = |force: bool| {
            let (probe, settings) = (probe.clone(), settings.clone());
            tokio::spawn(async move { probe.check(1, force, &settings).await })
        };
        let (first, second) = (check(false), check(true));
        // Both have arrived and wait on the lock.
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(held);
        let (first, second) = (first.await.unwrap(), second.await.unwrap());
        assert_eq!(first["state"], "missing");
        assert_eq!(first, second);
        assert_eq!(probe.probes.load(Ordering::SeqCst), 1);
    }
}
