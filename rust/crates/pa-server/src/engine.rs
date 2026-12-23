//! The `--engine rust` board run (design §12b.4 item 10, task 3.10 a): the
//! steps of `cli.ts` `main` and `PixelAgentsServer.start` that part (a)
//! owns: arguments, the persisted token, the rotate guard, the listener,
//! discovery files, the start-up lines and a graceful stop.
//!
//! Scope: one run per board process; nothing survives it but the token file.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs};

use crate::agent_api::AgentApi;
use crate::args::{self, BoardArgs, Parsed};
use crate::auth;
use crate::company::services::Services;
use crate::discovery::{
    self, SERVER_JSON_DIR, SERVER_REGISTRY_PROTOCOL_VERSION, STANDALONE_TOKEN_FILE_NAME,
    ServerConfig, StandaloneAccess,
};
use crate::front_door::{Extensions, FrontDoor, FrontDoorConfig, ProofFiles};
use crate::ingress::PendingIngress;
use crate::share::Shares;
use crate::surface::{Surface, SurfaceIngress, SurfaceParts};
use crate::terminals::Terminals;
use crate::voice_routes::VoiceRoutes;

/// `TERMINAL_DISABLED_BY_FLAG_REASON`.
const TERMINAL_DISABLED_BY_FLAG_REASON: &str = "Terminal disabled with --no-terminal.";
/// How long open connections get to finish after a stop is asked.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);
/// How long the library may look for a proof file.
const PROOF_DEADLINE: Duration = Duration::from_secs(30);

/// What one board run starts from.
pub struct Launch {
    /// Board arguments, `--engine` already removed.
    pub argv: Vec<String>,
    /// The home holding `.pixel-agents` (`os.homedir()`).
    pub home: PathBuf,
    /// `dist/`: the SPA is `dist/webview`.
    pub dist_root: PathBuf,
}

/// The home directory as Node's `os.homedir()` reads it.
#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Resolves when the operator asks the board to stop (Ctrl+C, or SIGTERM on Unix).
pub async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
}

pub(crate) fn pid_alive(pid: u32) -> bool {
    !matches!(NativeOs.probe(pid), ProbeResult::Absent)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// `reportTerminalStatus` (`cli.ts:253-288`), and the handshake's terminal answer.
fn terminal_ingress(args: &BoardArgs) -> PendingIngress {
    if !args.terminal {
        println!(
            "[Pixel Agents] Terminal disabled (--no-terminal): agents can be watched but not launched from the browser."
        );
        return PendingIngress::new(TERMINAL_DISABLED_BY_FLAG_REASON.to_owned());
    }
    println!("[Pixel Agents] Terminal enabled (via pa-services)");
    if !auth::is_loopback_host(Some(&args.host)) {
        eprintln!(
            "[Pixel Agents] WARNING: bound to {}, not loopback. The terminal is a shell:
[Pixel Agents] anyone who can reach this port AND has the auth token can run commands
[Pixel Agents] as you, and plain HTTP sends that token unencrypted. Behind a reverse
[Pixel Agents] proxy (e.g. Tailscale Serve), keep --host 127.0.0.1 and pass the proxy's
[Pixel Agents] name with --allowed-host instead.",
            args.host
        );
    }
    PendingIngress::with_terminal()
}

/// The (c) surfaces over the booted company: terminals, shares, agent API, voice, and the
/// ingress in front of the company core.
fn surfaces(
    launch: &Launch,
    args: &BoardArgs,
    booted: &crate::company::boot::Booted,
) -> (Extensions, Arc<Surface>) {
    let company = &booted.company;
    let services = Arc::clone(&company.services);
    company.families.set_terminal(args.terminal);
    let terminals = Terminals::new(Arc::clone(&services), args.terminal);
    let shares = Shares::new(
        Arc::clone(&terminals),
        Arc::clone(&services),
        Arc::clone(&company.herdr),
    );
    let surface = Surface::new(SurfaceParts {
        inner: Arc::new(crate::company::dispatch::CompanyIngress(Arc::clone(
            company,
        ))),
        terminals: Arc::clone(&terminals),
        shares: Arc::clone(&shares),
        hub: Arc::clone(&booted.hub),
        home: launch.home.clone(),
        services: Arc::clone(&services),
    });
    let ext = Extensions {
        terminals: Some(terminals),
        shares: Some(shares),
        agent: Some(Arc::new(AgentApi::new(Arc::clone(company)))),
        voice: Some(Arc::new(VoiceRoutes::new(Arc::clone(&services)))),
        proofs: Some(proof_files(services)),
    };
    (ext, surface)
}

/// Looks a proof id up in the library, which answers only a real path inside a project it searched.
fn proof_files(services: Arc<Services>) -> ProofFiles {
    Arc::new(move |id| {
        let services = Arc::clone(&services);
        Box::pin(async move {
            let wanted = serde_json::json!({ "proofId": id });
            let found = services
                .call("library.resolveProof", wanted, PROOF_DEADLINE)
                .await;
            found.ok()?.as_str().map(PathBuf::from)
        })
    })
}

/// Runs one board until `stop` resolves; returns the process exit code.
pub async fn run_with(launch: Launch, stop: impl Future<Output = ()>) -> i32 {
    let args = match args::parse(&launch.argv) {
        Ok(Parsed::Run(args)) => args,
        Ok(Parsed::Help) => {
            println!("{}", args::usage());
            return 0;
        }
        Err(message) => {
            eprintln!("[Pixel Agents] {message}");
            return 1;
        }
    };
    match serve(&launch, &args, stop).await {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("Failed to start server: Error: {message}");
            1
        }
    }
}

fn rotate_guard(launch: &Launch, args: &BoardArgs) -> Result<(), String> {
    let registry = discovery::read_and_prune_registry(&launch.home, &pid_alive);
    if !args.rotate_token {
        return Ok(());
    }
    match registry.iter().find(|entry| entry.serves_spa) {
        Some(running) => Err(format!(
            "A standalone server is already running (PID {}, port {}) and would keep accepting the old token. Stop it, then run --rotate-token again.",
            running.pid, running.port
        )),
        None => Ok(()),
    }
}

async fn serve(
    launch: &Launch,
    args: &BoardArgs,
    stop: impl Future<Output = ()>,
) -> Result<(), String> {
    rotate_guard(launch, args)?;
    let token = discovery::load_or_create_token(&launch.home, args.rotate_token)?;
    let pending = terminal_ingress(args);
    let listener = tokio::net::TcpListener::bind((args.host.as_str(), args.port.unwrap_or(0)))
        .await
        .map_err(|e| format!("listen {}:{}: {e}", args.host, args.port.unwrap_or(0)))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let booted = crate::company::boot::start(crate::company::boot::BootArgs {
        home: &launch.home,
        dist_dir: &launch.dist_root,
        workspace: &args.workspace,
        // browserReaperEnabled: --no-browser-reaper or PIXEL_AGENTS_BROWSER_REAPER=0 turns it off.
        reaper_enabled: args.browser_reaper
            && std::env::var("PIXEL_AGENTS_BROWSER_REAPER").ok().as_deref() != Some("0"),
        pending,
    })
    .await
    .map_err(|e| format!("company core: {e}"))?;
    let (ext, surface) = surfaces(launch, args, &booted);
    let terminals = ext.terminals.clone();
    let door = FrontDoor::with_extensions(
        FrontDoorConfig {
            token: token.clone(),
            bind_host: args.host.clone(),
            allowed_hosts: args.allowed_hosts.clone(),
            static_dir: Some(launch.dist_root.join("webview")),
            ingress: Arc::new(SurfaceIngress(Arc::clone(&surface))),
            view_source: Arc::clone(&booted.company.registry)
                as Arc<dyn crate::egress::CompanyViewSource>,
        },
        ext,
    );
    door.hub().observe(surface.broadcast_observer());
    let _ = booted.hub.set(door.hub());
    let config = ServerConfig {
        port,
        pid: std::process::id(),
        token,
        started_at: now_ms(),
        serves_spa: true,
        protocol: SERVER_REGISTRY_PROTOCOL_VERSION,
        standalone: Some(StandaloneAccess {
            // What the operator asked for (Node records the flag, not whether a PTY loaded).
            terminal: args.terminal,
            host: args.host.clone(),
            allowed_hosts: discovery::normalized_allowed_hosts(&args.allowed_hosts),
        }),
    };
    for failure in discovery::write_discovery(&launch.home, &config) {
        eprintln!("[Pixel Agents] {failure}");
    }
    println!("[Pixel Agents] Server: listening on 127.0.0.1:{port}");
    print_ready(args, &config);
    let stopped = Arc::new(tokio::sync::Notify::new());
    let graceful = Arc::clone(&stopped);
    let server = axum::serve(listener, door.router())
        .with_graceful_shutdown(async move { graceful.notified().await })
        .into_future();
    tokio::pin!(server);
    tokio::select! {
        result = &mut server => {
            discovery::remove_discovery(&launch.home, &config);
            return result.map_err(|e| e.to_string());
        }
        () = stop => {}
    }
    println!("\nShutting down...");
    // Child terminals go first, as Node's `ptyManager.disposeAll()` (`cli.ts:520-523`).
    if let Some(terminals) = terminals {
        terminals.dispose_all().await;
    }
    stopped.notify_one();
    // Upgraded sockets do not hold the graceful stop; a stuck connection gets a bound.
    let _ = tokio::time::timeout(SHUTDOWN_GRACE, server).await;
    discovery::remove_discovery(&launch.home, &config);
    Ok(())
}

fn print_ready(args: &BoardArgs, config: &ServerConfig) {
    if args.rotate_token {
        println!(
            "[Pixel Agents] Server token rotated: URLs carrying the old token no longer grant access. Open the new URL below on each device."
        );
    }
    let display_host =
        if auth::WILDCARD_HOSTNAMES.contains(&args.host.as_str()) || args.host.is_empty() {
            "127.0.0.1"
        } else {
            args.host.as_str()
        };
    let url = format!(
        "http://{display_host}:{}/?token={}",
        config.port, config.token
    );
    let shown = if args.hide_token {
        format!(
            "{} (token: ~/{SERVER_JSON_DIR}/{STANDALONE_TOKEN_FILE_NAME})",
            auth::redact_token_query(&url)
        )
    } else {
        url
    };
    println!("\n  Pixel Agents server running at {shown}\n");
}
