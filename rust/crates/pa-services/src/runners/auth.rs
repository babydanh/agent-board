//! The Claude Code auth probe (port of `claudeAuth.ts`): `claude auth status` with argv, cached
//! for a minute and shared between concurrent callers. Only `loggedIn` and `authMethod` of the
//! answer are read; nothing else from the output is kept or logged. The cache belongs to one
//! Node generation: a new Node starts from `unknown` as a new Node process does.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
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
    probing: AtomicBool,
}

impl AuthProbe {
    /// The current status for `generation`: a fresh cached one unless `force`; a probe already in
    /// flight is shared, forced or not.
    pub(super) async fn check(
        &self,
        generation: u64,
        force: bool,
        settings: &RunnersSettings,
    ) -> Value {
        let sharing = self.probing.load(Ordering::SeqCst);
        let mut cached = self.cached.lock().await;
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
        self.probing.store(true, Ordering::SeqCst);
        let state = probe(settings).await;
        self.probing.store(false, Ordering::SeqCst);
        let status = json!({
            "state": state.as_str(),
            "checkedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        });
        cached.status = Some((status.clone(), Instant::now()));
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
