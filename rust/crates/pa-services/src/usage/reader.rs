//! The four reads of `UsageControl` (`OmpUsageReader` in `usagePage.ts`) and
//! their caches. Nothing runs until a request arrives: no timers, no polling.
//! Each read has its own cache slot (see `cache.rs`); Claude scans are
//! serialised and the last complete reply per window is reused. No lock is
//! held across the reverse call into Node or across a process.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use pa_rpc::Hub;
use serde_json::{Map, Value, json};

use super::cache::{ReadCache, Windows};
use super::claude::{
    ScanOptions, Scanner, accounts_from_home_names, build_claude_accounts, parse_session_accounts,
};
use super::clock::{Clock, iso_from_ms, local_day_key, system_clock, window_start_ms};
use super::error::{Code, UsageError, read_failed};
use super::payload::{
    clients_argv, history_argv, limits_body, parse_clients_payload, parse_history_payload,
};
use super::quota::{Kind, QuotaState, TIMEOUT_MS, USAGE_ARGV, outcome_of_run};
use super::redact::{MESSAGE_MAX_LEN, redact_quota_text};
use super::runner::{resolve_omp_command, run};
use super::stats::{Range, read_omp_stats_db};

/// The limits, history and stats cache windows and the history deadline
/// (`COMPANY_USAGE_*` in `constants.ts`).
const LIMITS_WINDOWS: Windows = Windows {
    ttl_ms: 60_000,
    force_min_interval_ms: 60_000,
};
const HISTORY_WINDOWS: Windows = Windows {
    ttl_ms: 300_000,
    force_min_interval_ms: 30_000,
};
const STATS_WINDOWS: Windows = Windows {
    ttl_ms: 300_000,
    force_min_interval_ms: 30_000,
};
const HISTORY_TIMEOUT_MS: u64 = 30_000;
const CLAUDE_TTL_MS: i64 = 120_000;
const CLAUDE_MIN_INTERVAL_MS: i64 = 15_000;
const CLAUDE_SCAN_BUDGET_BYTES: u64 = 256 * 1024 * 1024;
const CLAUDE_CHUNK_BYTES: u64 = 4 * 1024 * 1024;
const CLAUDE_MAX_WINDOW_DAYS: i64 = 30;
const CLAUDE_MAX_DEPTH: u32 = 3;

/// The usage reader the service wires into the registry.
pub(crate) struct Reader {
    hub: Hub,
    clock: Clock,
    /// Holds ~/.omp/stats.db, ~/.claude/projects and the session map.
    home: PathBuf,
    quota: Mutex<QuotaState>,
    limits: ReadCache,
    history: ReadCache,
    stats: ReadCache,
    /// Scans run one at a time; a request queued behind another reads only what is new by then.
    scanner: tokio::sync::Mutex<Scanner>,
    /// The last complete reply per window. An incomplete reply is never reused.
    claude_done: Mutex<HashMap<i64, (Value, i64)>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Reader {
    /// A reader that reaches Node through `hub`; the home folder is the user's.
    pub(crate) fn new(hub: Hub) -> Self {
        Self::with_clock(
            hub,
            system_clock(),
            std::env::home_dir().unwrap_or_default(),
        )
    }

    /// A reader on `clock` that reads the files under `home`.
    fn with_clock(hub: Hub, clock: Clock, home: PathBuf) -> Self {
        Self {
            hub,
            home,
            quota: Mutex::new(QuotaState::default()),
            limits: ReadCache::new(LIMITS_WINDOWS, clock.clone()),
            history: ReadCache::new(HISTORY_WINDOWS, clock.clone()),
            stats: ReadCache::new(STATS_WINDOWS, clock.clone()),
            scanner: tokio::sync::Mutex::new(Scanner::default()),
            claude_done: Mutex::new(HashMap::new()),
            clock,
        }
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn iso(&self) -> String {
        iso_from_ms(self.now())
    }

    /// Account limits; `cached` says whether the cache answered.
    ///
    /// # Errors
    /// `usage_unavailable`, `usage_read_failed` or `usage_payload_invalid`.
    pub(crate) async fn limits(&self, force: bool) -> Result<Value, UsageError> {
        let (mut value, cached) = self
            .limits
            .get("limits", force, || {
                self.logged("limits".to_owned(), self.read_limits())
            })
            .await?;
        if let Value::Object(map) = &mut value {
            map.insert("cached".to_owned(), cached.into());
        }
        Ok(value)
    }

    /// Recorded limit snapshots and per-client burn for the window.
    ///
    /// # Errors
    /// As `limits`.
    pub(crate) async fn history(&self, days: i64, force: bool) -> Result<Value, UsageError> {
        let read = || self.logged(format!("history {days}d"), self.read_history(days));
        self.history
            .get(&days.to_string(), force, read)
            .await
            .map(|(value, _)| value)
    }

    /// The stats roll-up of the window.
    ///
    /// # Errors
    /// `usage_unavailable` without a stats.db, `usage_read_failed` when it cannot be read.
    pub(crate) async fn stats(&self, range: Range, force: bool) -> Result<Value, UsageError> {
        let read = || self.logged(format!("stats {}", range.as_str()), self.read_stats(range));
        self.stats
            .get(range.as_str(), force, read)
            .await
            .map(|(value, _)| value)
    }

    /// Claude Code usage per account.
    ///
    /// # Errors
    /// None in practice: an unreadable folder reads as an empty complete scan.
    pub(crate) async fn claude(&self, days: i64, force: bool) -> Result<Value, UsageError> {
        let max_age = if force {
            CLAUDE_MIN_INTERVAL_MS
        } else {
            CLAUDE_TTL_MS
        };
        if let Some((value, read_at)) = locked(&self.claude_done).get(&days)
            && self.now() - read_at < max_age
        {
            return Ok(value.clone());
        }
        let value = self
            .logged(format!("claude {days}d"), self.read_claude(days))
            .await?;
        if value["complete"] == true {
            locked(&self.claude_done).insert(days, (value.clone(), self.now()));
        }
        Ok(value)
    }

    async fn read_limits(&self) -> Result<Value, UsageError> {
        let started_at = self.now();
        let ran = locked(&self.quota).should_run(started_at);
        if ran {
            self.refresh_quota(started_at).await?;
        }
        let refresh = locked(&self.quota).result();
        limits_body(&refresh, &self.iso()).map(Value::Object)
    }

    /// One `omp usage` attempt, its outcome stored in the quota state.
    async fn refresh_quota(&self, started_at: i64) -> Result<(), UsageError> {
        // Resolved before the cooldown is consumed: a command that cannot be resolved spawns
        // nothing, so it may be retried at once.
        let command = resolve_omp_command(&self.hub).await?;
        locked(&self.quota).begin_attempt(started_at);
        let mut argv = command.args;
        argv.extend(USAGE_ARGV.map(str::to_owned));
        let result = run(
            &command.file,
            &argv,
            &command.cwd,
            Duration::from_millis(TIMEOUT_MS),
        )
        .await;
        let outcome = outcome_of_run(&result, TIMEOUT_MS);
        if outcome.kind != Kind::Available {
            let text = redact_quota_text(&outcome.message, MESSAGE_MAX_LEN);
            eprintln!("[Quota] {}: {text}", outcome.kind.as_str());
        }
        locked(&self.quota).apply(&outcome);
        Ok(())
    }

    async fn read_history(&self, days: i64) -> Result<Value, UsageError> {
        let (history, clients) = tokio::join!(
            self.run_omp(history_argv(days), "usage history"),
            self.run_omp(clients_argv(days), "usage clients"),
        );
        // Both runs are checked before either output is parsed, as Node's Promise.all.
        let (history, clients) = (history?, clients?);
        let (since_at, entries) = parse_history_payload(&history)?;
        let clients = parse_clients_payload(&clients)?;
        Ok(json!({
            "generatedAt": self.iso(),
            "sinceAt": since_at,
            "days": days,
            "entries": entries,
            "clients": clients,
        }))
    }

    /// Runs one OMP read. Any non-zero exit or timeout is `usage_read_failed`.
    async fn run_omp(&self, argv: Vec<String>, label: &str) -> Result<String, UsageError> {
        let command = resolve_omp_command(&self.hub).await?;
        let mut full = command.args;
        full.extend(argv);
        let timeout = Duration::from_millis(HISTORY_TIMEOUT_MS);
        let result = run(&command.file, &full, &command.cwd, timeout).await;
        if result.timed_out {
            return Err(read_failed(&format!(
                "{label} quá thời gian {HISTORY_TIMEOUT_MS} ms."
            )));
        }
        if result.exit_code != Some(0) {
            let stderr = result.stderr.trim();
            let detail = if stderr.is_empty() {
                "không có thông báo lỗi."
            } else {
                stderr
            };
            let code = result
                .exit_code
                .map_or_else(|| "null".to_owned(), |code| code.to_string());
            return Err(read_failed(&format!(
                "{label} thoát với mã {code}: {detail}"
            )));
        }
        Ok(result.stdout)
    }

    async fn read_stats(&self, range: Range) -> Result<Value, UsageError> {
        let db_path = self.home.join(".omp").join("stats.db");
        let now = self.now();
        let generated_at = self.iso();
        let read =
            tokio::task::spawn_blocking(move || read_omp_stats_db(&db_path, range, now)).await;
        let body = read.map_err(|error| {
            UsageError::plain(
                Code::ReadFailed,
                format!("Không đọc được ~/.omp/stats.db: {error}"),
            )
        })??;
        let mut reply = Map::new();
        reply.insert("generatedAt".to_owned(), generated_at.into());
        reply.extend(body);
        Ok(Value::Object(reply))
    }

    /// One bounded scan pass, then the window's totals per account. Only names are read from the
    /// home folder.
    async fn read_claude(&self, days: i64) -> Result<Value, UsageError> {
        // The scanner stays locked for the pass and the totals, so a queued request sees its
        // result; its window starts when it runs, as in Node.
        let mut scanner = self.scanner.lock().await;
        let now = self.now();
        let since_ms = window_start_ms(days, now);
        let options = ScanOptions {
            projects_dir: self.home.join(".claude").join("projects"),
            min_mtime_ms: ms_to_f64(window_start_ms(CLAUDE_MAX_WINDOW_DAYS, now)),
            window_min_mtime_ms: ms_to_f64(since_ms),
            budget_bytes: CLAUDE_SCAN_BUDGET_BYTES,
            chunk_bytes: CLAUDE_CHUNK_BYTES,
        };
        let progress = scanner.scan(&options, CLAUDE_MAX_DEPTH).await;
        let session_map = tokio::fs::read(self.home.join(".claude-session-acc.json")).await;
        let session_map = session_map.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let home_names = home_names(&self.home).await;
        let accounts = build_claude_accounts(
            scanner.buckets(),
            &parse_session_accounts(&session_map.unwrap_or_default()),
            &accounts_from_home_names(&home_names),
            &local_day_key(since_ms),
        );
        let mut reply = json!({
            "generatedAt": self.iso(),
            "days": days,
            "sinceAt": iso_from_ms(since_ms),
            "complete": progress.complete,
            "scannedBytes": progress.scanned_bytes,
            "totalBytes": progress.total_bytes,
            "accounts": accounts,
        });
        if let (Some(last), Some(map)) = (scanner.last_activity_ms(), reply.as_object_mut()) {
            map.insert("lastActivityAt".to_owned(), iso_from_ms(last).into());
        }
        Ok(reply)
    }

    /// Logs a failed read (redacted, as Node's logger does) and passes it on.
    async fn logged<T>(
        &self,
        label: String,
        read: impl Future<Output = Result<T, UsageError>>,
    ) -> Result<T, UsageError> {
        let result = read.await;
        if let Err(error) = &result {
            eprintln!(
                "[Usage] {label} failed: {}",
                redact_quota_text(&error.message, MESSAGE_MAX_LEN)
            );
        }
        result
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "epoch ms of a real date is far below 2^53"
)]
fn ms_to_f64(ms: i64) -> f64 {
    ms as f64
}

/// The names in the home folder; an unreadable folder has none.
async fn home_names(home: &std::path::Path) -> Vec<String> {
    let Ok(mut entries) = tokio::fs::read_dir(home).await else {
        return Vec::new();
    };
    let mut names = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;

    const QUEUED_AT: i64 = 1_790_914_741_315;
    const SCANNED_AT: i64 = QUEUED_AT + 3 * 86_400_000;

    #[tokio::test]
    async fn claude_read_queued_behind_a_scan_should_take_its_window_when_it_runs() {
        let home = super::super::testing::TempDir::new();
        let now = Arc::new(AtomicI64::new(QUEUED_AT));
        let clock: Clock = {
            let now = Arc::clone(&now);
            Arc::new(move || now.load(Ordering::SeqCst))
        };
        let reader = Arc::new(Reader::with_clock(
            Hub::default(),
            clock,
            home.path().to_path_buf(),
        ));
        let scan = reader.scanner.lock().await;
        let queued = tokio::spawn({
            let reader = Arc::clone(&reader);
            async move { reader.read_claude(7).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        now.store(SCANNED_AT, Ordering::SeqCst);
        drop(scan);
        let reply = queued
            .await
            .expect("the read ends")
            .expect("an empty home reads");
        assert_eq!(
            reply["sinceAt"],
            iso_from_ms(window_start_ms(7, SCANNED_AT))
        );
    }
}
