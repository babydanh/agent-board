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
use crate::company::family::Families;
use crate::company::ledger::Ledger;
use crate::company::registry::{Broadcast, Registry};
use crate::company::services::{ALL_SERVICES, Services};
use crate::company::work::{Work, WorkLife};
use crate::company::{coordinator, omp, p2};
use crate::egress::path_key;
use crate::front_door::Hub;
use crate::ingress::PendingIngress;

/// Where broadcasts go once the front door exists.
pub type HubSlot = Arc<OnceLock<Arc<Hub>>>;

/// The work items family, once it exists (the slices' reverse calls arrive after the start).
type WorkSlot = Arc<OnceLock<Arc<Work>>>;

/// The reverse calls the slices make (`client.handle` in the Node stubs).
struct Reverse {
    service: &'static str,
    registry: Arc<Registry>,
    dist_dir: PathBuf,
    workspace: String,
    work: WorkSlot,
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
        let work = self.work.get().cloned();
        if self.service == "projects" {
            return projects_reverse(work, method, params);
        }
        if matches!(self.service, "workItems" | "squad") {
            return match work {
                Some(work) => work.reverse(self.service, method, params),
                None => Box::pin(async { Err(RpcError::NotConnected) }),
            };
        }
        if (self.service, method) == ("library", "workItemRestore") {
            let id = params["id"].as_str().unwrap_or("").to_owned();
            return Box::pin(async move {
                match work {
                    Some(work) => work.restore(&id).await.map(Value::Bool),
                    None => Ok(json!(false)),
                }
            });
        }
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
            ("library", "workItemArchive") => {
                Ok(json!(work.map_or_else(Vec::new, |w| w.archived())))
            }
            _ => Err(RpcError::MethodNotFound(format!(
                "{}.{method}",
                self.service
            ))),
        };
        Box::pin(async move { result })
    }
}

/// The projects slice's reverse calls (`client.handle` of `rust/projects.ts`): the folders'
/// squad settings; the chat calls need the coordinator, which the Rust core does not run yet.
fn projects_reverse(
    work: Option<Arc<Work>>,
    method: &str,
    params: Value,
) -> BoxFuture<Result<Value, RpcError>> {
    let method = method.to_owned();
    Box::pin(async move {
        let Some(work) = work else {
            return Err(RpcError::NotConnected);
        };
        match method.as_str() {
            "folderSettings" => Ok(json!(work.folder_settings())),
            "applySettings" => {
                let text = |key: &str| params[key].as_str().unwrap_or("").to_owned();
                let Some(settings) = params.get("settings").filter(|s| s.is_object()) else {
                    return Ok(Value::Null);
                };
                work.apply_settings(&text("folder"), settings.clone(), &text("key"))
                    .await?;
                Ok(Value::Null)
            }
            other => Err(coordinator::reverse_unavailable("projects", other)),
        }
    })
}

fn handlers(
    registry: &Arc<Registry>,
    dist_dir: &Path,
    workspace: &str,
    work: &WorkSlot,
) -> Handlers {
    [
        "usage",
        "reaper",
        "herdr",
        "ledger",
        "library",
        "workItems",
        "squad",
        "projects",
    ]
    .into_iter()
    .fold(Handlers::new(), |handlers, service| {
        let reverse = Reverse {
            service,
            registry: Arc::clone(registry),
            dist_dir: dist_dir.to_path_buf(),
            workspace: workspace.to_owned(),
            work: Arc::clone(work),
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

/// The registry a folder frame asks for a recount (set once the registry exists).
type RecountSlot = Arc<std::sync::OnceLock<std::sync::Weak<Registry>>>;

/// `changesWorkCounts` (`workspaceRegistry.ts:79-85, 483`): a folder frame other than text
/// deltas and session logs (terminal frames carry no folder) may change the counts.
fn changes_work_counts(message: &Value) -> bool {
    let kind = message.get("type").and_then(Value::as_str).unwrap_or("");
    message.get("workspacePath").is_some()
        && !matches!(kind, "companyTextDelta" | "companySessionLog")
}

/// The board's broadcast, bound to the hub once the front door exists.
fn broadcast_to(slot: &HubSlot, recount: &RecountSlot) -> Broadcast {
    let slot = Arc::clone(slot);
    let recount = Arc::clone(recount);
    Arc::new(move |message: &Value| {
        if changes_work_counts(message)
            && let Some(registry) = recount.get().and_then(std::sync::Weak::upgrade)
        {
            Registry::schedule_recount(&registry);
        }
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
    let recount: RecountSlot = Arc::default();
    let broadcast = broadcast_to(&hub, &recount);
    let registry = Arc::new(Registry::new(
        args.home.to_path_buf(),
        Arc::clone(&broadcast),
    ));
    let _ = recount.set(Arc::downgrade(&registry));
    registry.set_dist_dir(args.dist_dir.to_path_buf());
    Registry::watch_presence(&registry);
    let work_slot: WorkSlot = Arc::default();
    let services = Services::start(
        ALL_SERVICES,
        &pa_services::Settings::from_env(),
        handlers(&registry, args.dist_dir, args.workspace, &work_slot),
    )
    .await?;
    let services = Arc::new(services);
    let work = Work::new(
        Arc::clone(&services),
        Arc::clone(&broadcast),
        args.dist_dir.to_path_buf(),
    );
    let _ = work_slot.set(Arc::clone(&work));
    wire_work(&services, &work);
    let families = Families::new(Arc::clone(&services), &registry);
    registry.set_life(Arc::new(WorkLife {
        work: Arc::clone(&work),
        families: Arc::clone(&families),
    }));
    // The projects stub's attach (`runtime(side)` pushes the replica), and the local git guard
    // `server.ts` starts with the board.
    families.push_replica().await;
    families.start_local_guard(args.dist_dir).await;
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
        work,
        families,
        ledger: Ledger::new(Arc::clone(&services)),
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

/// The work items and squad pushes: states, squad live lines and leader turn lines.
fn wire_work(services: &Services, work: &Arc<Work>) {
    let dir_of = |params: &Value| params["namespaceDir"].as_str().unwrap_or("").to_owned();
    let items = Arc::clone(work);
    services.on(
        "workItems.state",
        Arc::new(move |params: &Value| items.apply_items(&dir_of(params), params)),
    );
    let squad = Arc::clone(work);
    services.on(
        "squad.state",
        Arc::new(move |params: &Value| squad.apply_squad(&dir_of(params), params)),
    );
    let live = Arc::clone(work);
    services.on(
        "squad.live",
        Arc::new(move |params: &Value| live.publish_live(&dir_of(params), &params["message"])),
    );
    let turns = Arc::clone(work);
    services.on(
        "runners.turnLive",
        Arc::new(move |params: &Value| turns.turn_live(params)),
    );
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
