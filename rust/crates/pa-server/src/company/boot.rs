//! Starts the company core of a `--engine rust` board: the folder registry,
//! the ported slices in process with the reverse calls they make into the
//! board (Node's side of `server/src/rust/*.ts`), and the broadcasts they push.
//!
//! Scope: once per board process.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pa_rpc::{BoxFuture, Registry as Handlers, RpcError, Service};
use serde_json::{Value, json};

use crate::company::dispatch::{Company, Parts};
use crate::company::registry::{Broadcast, Registry};
use crate::company::services::{ALL_SERVICES, Services};
use crate::company::{omp, p2};
use crate::egress::path_key;
use crate::front_door::Hub;
use crate::ingress::PendingIngress;

/// Where broadcasts go once the front door exists.
pub type HubSlot = Arc<OnceLock<Arc<Hub>>>;

/// The reverse calls the slices make (`client.handle` in the Node stubs).
struct Reverse {
    service: &'static str,
    registry: Arc<Registry>,
    dist_dir: PathBuf,
    workspace: String,
}

/// `FolderScope.folderOf`: the open folder holding `cwd`, if any.
fn folder_of(registry: &Registry, cwd: &str) -> Value {
    let key = path_key(cwd);
    let sep = std::path::MAIN_SEPARATOR.to_string();
    registry
        .open_folders()
        .iter()
        .find(|f| {
            key == f.key || key.starts_with(&format!("{}{sep}", f.key.trim_end_matches(&sep)))
        })
        .map_or(Value::Null, |f| json!(f.path))
}

fn first_text(params: &Value) -> String {
    params
        .get(0)
        .or(Some(params))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

impl Service for Reverse {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let result = match (self.service, method) {
            ("usage" | "reaper", "command" | "resolveCommand") => {
                omp::usage_command(&self.dist_dir, &self.workspace).map_err(|f| {
                    RpcError::service("Error", Some(&f.code), f.message.unwrap_or_default())
                })
            }
            ("herdr" | "ledger", "workspaceFor") => {
                Ok(folder_of(&self.registry, &first_text(&params)))
            }
            ("ledger", "extraRepoPaths") => Ok(json!(
                self.registry
                    .open_folders()
                    .iter()
                    .map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            )),
            // No work item service runs under the Rust engine yet: nothing archived to restore.
            ("library", "workItemArchive") => Ok(json!([])),
            ("library", "workItemRestore") => Ok(json!(false)),
            _ => Err(RpcError::MethodNotFound(format!(
                "{}.{method}",
                self.service
            ))),
        };
        Box::pin(async move { result })
    }
}

fn handlers(registry: &Arc<Registry>, dist_dir: &Path, workspace: &str) -> Handlers {
    ["usage", "reaper", "herdr", "ledger", "library"]
        .into_iter()
        .fold(Handlers::new(), |handlers, service| {
            let reverse = Reverse {
                service,
                registry: Arc::clone(registry),
                dist_dir: dist_dir.to_path_buf(),
                workspace: workspace.to_owned(),
            };
            handlers.with(service, Arc::new(reverse))
        })
}

/// What the board needs from its company core.
pub struct Booted {
    /// The core, for the ingress.
    pub company: Arc<Company>,
    /// Fill it with the front door's hub; broadcasts before that are dropped.
    pub hub: HubSlot,
}

/// The board's broadcast, bound to the hub once the front door exists.
fn broadcast_to(slot: &HubSlot) -> Broadcast {
    let slot = Arc::clone(slot);
    Arc::new(move |message: &Value| {
        if message.get("type").and_then(Value::as_str) == Some("companySnapshot") {
            let bytes = serde_json::to_vec(message).map_or(0, |b| b.len());
            println!("[Pixel Agents] companySnapshot broadcast: {bytes} bytes");
        }
        if let Some(hub) = slot.get() {
            hub.broadcast(message);
        }
    })
}

/// Settings of the board the company core needs.
pub struct BootArgs<'a> {
    /// The home of config.json and the company namespaces.
    pub home: &'a Path,
    /// `dist/` of the board.
    pub dist_dir: &'a Path,
    /// `--workspace`: the folder opened at start.
    pub workspace: &'a str,
    /// `browserReaperEnabled`.
    pub reaper_enabled: bool,
    /// The refusals and pending answers for every other message.
    pub pending: PendingIngress,
}

/// Starts the core and opens the start folder.
///
/// # Errors
/// The in-process RPC loopback could not start.
pub async fn start(args: BootArgs<'_>) -> std::io::Result<Booted> {
    let hub: HubSlot = Arc::default();
    let broadcast = broadcast_to(&hub);
    let registry = Arc::new(Registry::new(
        args.home.to_path_buf(),
        Arc::clone(&broadcast),
    ));
    let services = Services::start(
        ALL_SERVICES,
        &pa_services::Settings::from_env(),
        handlers(&registry, args.dist_dir, args.workspace),
    )
    .await?;
    let services = Arc::new(services);
    for method in ["herdr.agents", "herdr.screen"] {
        let push = Arc::clone(&broadcast);
        services.on(method, Arc::new(move |message: &Value| push(message)));
    }
    for method in ["reaper.log", "library.log", "ledger.log", "projects.log"] {
        services.on(
            method,
            Arc::new(|line: &Value| {
                eprintln!(
                    "[Pixel Agents] {}",
                    line.get("message").and_then(Value::as_str).unwrap_or("")
                );
            }),
        );
    }
    let (herdr, reaper) = (
        services.mirror("herdr").await,
        services.mirror("reaper").await,
    );
    let company = Company::new(Parts {
        registry: Arc::clone(&registry),
        services: Arc::clone(&services),
        herdr,
        reaper,
        reaper_enabled: args.reaper_enabled,
        dist_dir: args.dist_dir.to_path_buf(),
        pending: args.pending,
    });
    wire_pushes(&company, &broadcast);
    let start = [
        ("herdr.start", json!([])),
        ("reaper.start", json!([args.reaper_enabled])),
    ];
    for (method, params) in start {
        if let Err(error) = services.call(method, params, Duration::from_secs(30)).await {
            eprintln!("[Pixel Agents] rust {method} failed: {error}");
        }
    }
    if let Err(failure) = registry.open(args.workspace).await {
        eprintln!(
            "[Pixel Agents] Company folder not opened: {}",
            failure.message.unwrap_or(failure.code)
        );
    }
    Ok(Booted { company, hub })
}

/// Pushes that need the core: the reaper's status and the library's routed replies.
fn wire_pushes(company: &Arc<Company>, broadcast: &Broadcast) {
    let (push, status) = (Arc::clone(broadcast), Arc::downgrade(company));
    company.services.on(
        "reaper.status",
        Arc::new(move |_: &Value| {
            if let Some(company) = status.upgrade() {
                push(&p2::reaper_status(&company.reaper, company.reaper_enabled));
            }
        }),
    );
    let route = Arc::downgrade(company);
    company.services.on(
        "library.reply",
        Arc::new(move |params: &Value| {
            let (Some(company), Some(socket)) = (
                route.upgrade(),
                params.get("socketId").and_then(Value::as_str),
            ) else {
                return;
            };
            if let (Some(out), Some(message)) = (company.socket(socket), params.get("message")) {
                out.reply(message.clone());
            }
        }),
    );
}
