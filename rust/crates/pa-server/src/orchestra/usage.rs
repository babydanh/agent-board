//! F2: what is left per account, from `omp usage` through the usage service of the Board.
//! Read only while somebody looks; the service itself reads at most once a minute.

use std::sync::Arc;
use std::time::Duration;

use pa_domain::company::native_launch::RunnerCommand;
use pa_domain::company::pool::parse_iso_millis;
use pa_orchestra::contract::usage::{Account, AccountState, Usage, Window};
use pa_rpc::{BoxFuture, RpcError, Service};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use super::feature::{Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND, data};
use super::omp;
use crate::company::services::Services;

pub(super) const SPEC: Spec = Spec {
    name: "usage",
    build: Some(build),
};

/// How often an open topic asks again; the service caches for as long.
const EVERY: Duration = Duration::from_mins(1);
/// Longer than the service's own limit on `omp usage`.
const CALL_TIMEOUT: Duration = Duration::from_secs(40);
const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;

const NO_OMP: &str = "Không thấy omp trên máy này";
const UNREADABLE: &str = "Chưa đọc được hạn mức";
const OLD: &str = "Số cũ, lần đọc mới bị lỗi";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Feed {
        context: Arc::clone(context),
        services: OnceCell::new(),
    })
}

struct Feed {
    context: Arc<Context>,
    services: OnceCell<Services>,
}

/// Answers the service's question for the command to run.
struct Command {
    omp: RunnerCommand,
    cwd: String,
}

impl Service for Command {
    fn call(&self, method: &str, _params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let answer = if method == "command" {
            Ok(json!({ "file": self.omp.file, "args": self.omp.args, "cwd": self.cwd }))
        } else {
            Err(RpcError::MethodNotFound(method.to_owned()))
        };
        Box::pin(async move { answer })
    }
}

impl Feed {
    async fn start(&self) -> Result<Services, &'static str> {
        let config = &self.context.config;
        let command = Command {
            omp: omp::command(config).ok_or(NO_OMP)?,
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        };
        let handlers = pa_rpc::Registry::new().with("usage", Arc::new(command));
        let settings = pa_services::Settings::default();
        let started = Services::start("usage", &settings, handlers).await;
        started.map_err(|_| UNREADABLE)
    }

    async fn read(&self, force: bool) -> Usage {
        let services = match self.services.get_or_try_init(|| self.start()).await {
            Ok(services) => services,
            Err(trouble) => return unknown(trouble),
        };
        match services
            .call("usage.limits", json!([force]), CALL_TIMEOUT)
            .await
        {
            Ok(limits) => usage(&limits),
            Err(_) => unknown(UNREADABLE),
        }
    }
}

impl Feature for Feed {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "usage.refresh" => data(self.read(true).await),
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }

    fn open(self: Arc<Self>, _request: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move {
            loop {
                push.send(self.read(false).await).await?;
                tokio::time::sleep(EVERY).await;
            }
        })
    }
}

fn unknown(trouble: &str) -> Usage {
    Usage {
        trouble: Some(trouble.to_owned()),
        ..Usage::default()
    }
}

/// The service's `limits` reply as the page reads it.
fn usage(limits: &Value) -> Usage {
    let snapshots = limits["snapshots"].as_array().map(Vec::as_slice);
    let snapshots = snapshots.unwrap_or_default();
    let fetched = snapshots.iter().filter_map(|s| millis(&s["fetchedAt"]));
    let trouble = match limits["status"].as_str() {
        Some("available") => None,
        Some("unauthenticated") => Some("omp chưa đăng nhập tài khoản nào"),
        Some("unsupported") => Some("Chưa tài khoản nào báo hạn mức"),
        _ if snapshots.is_empty() => Some(UNREADABLE),
        _ => Some(OLD),
    };
    Usage {
        accounts: snapshots.iter().map(account).collect(),
        read_at: fetched.max(),
        trouble: trouble.map(str::to_owned),
    }
}

fn millis(time: &Value) -> Option<i64> {
    time.as_str().and_then(parse_iso_millis)
}

fn account(snapshot: &Value) -> Account {
    let state = match snapshot["status"].as_str() {
        Some("available") => AccountState::Ok,
        Some("stale") => AccountState::Old,
        Some("unauthenticated") => AccountState::SignedOut,
        _ => AccountState::Unknown,
    };
    let windows = snapshot["windows"].as_array().map(Vec::as_slice);
    Account {
        provider: snapshot["provider"].as_str().unwrap_or("?").to_owned(),
        name: snapshot["accountLabel"].as_str().map(str::to_owned),
        state,
        windows: windows.unwrap_or_default().iter().map(window).collect(),
    }
}

fn window(window: &Value) -> Window {
    let length = match window["durationMs"].as_u64() {
        Some(ms) if ms >= DAY_MS && ms % DAY_MS == 0 => format!("{} ngày", ms / DAY_MS),
        Some(ms) if ms >= HOUR_MS && ms % HOUR_MS == 0 => format!("{} giờ", ms / HOUR_MS),
        _ => window["label"].as_str().unwrap_or("?").to_owned(),
    };
    let tier = window["tier"].as_str().map(|tier| format!(" · {tier}"));
    let left = |used: f64| ((1.0 - used) * 100.0).round().clamp(0.0, 100.0);
    Window {
        label: length + tier.as_deref().unwrap_or_default(),
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=100"
        )]
        left_percent: window["usedFraction"].as_f64().map(|used| left(used) as u8),
        resets_at: millis(&window["resetAt"]),
    }
}
