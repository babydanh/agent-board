//! The lean server of the Orchestra app: its page, one WebSocket (`/ws/orchestra`, types in
//! `core/src/orchestra.ts`) and `/api/health`, on 127.0.0.1 only. A service of the Board runs here only
//! once a client uses the feature that needs it ([`feature`], one file per feature).
//!
//! [`serve`] is a library call for the desktop app and the command line alike: no global state, no
//! process exit; [`Running::shutdown`] ends the sockets and every Claude process.

mod client;
mod door;
pub mod feature;
mod registry;
mod shared;
mod socket;

mod accounts;
mod board;
mod changes;
mod cleanup;
mod defaults;
mod desk;
mod desktop;
mod engines;
mod habit;
mod history;
mod library;
mod machines;
mod mailbox;
mod notes;
mod omp;
mod pages;
mod relay;
mod routines;
mod sessions;
mod share;
mod terminal;
mod tools;
mod trace;
mod tree;
mod usage;
mod voice;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pa_domain::company::native_launch::RunnerCommand;
use pa_orchestra::service::{Config as ServiceConfig, OmpProgram, Service};
use pa_services::herdr::HerdrSettings;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinHandle;
use tower_http::services::{ServeDir, ServeFile};

pub use self::board::{Board, BoardSettings, Engine, Target};
pub use self::desktop::StartWithSystem;
use self::feature::{Context, Spec};
use self::registry::Registry;
pub use self::shared::redact::redact;
use crate::auth;
use crate::discovery::{SERVER_JSON_DIR, random_uuid};

/// Every feature. One that is not built yet refuses with "Chưa có"; a lane fills in its own file.
const FEATURES: [Spec; 22] = [
    accounts::SPEC,
    changes::SPEC,
    defaults::SPEC,
    cleanup::SPEC,
    tree::SPEC,
    desk::SPEC,
    desktop::SPEC,
    engines::SPEC,
    habit::SPEC,
    history::SPEC,
    library::SPEC,
    machines::SPEC,
    machines::plans::SPEC,
    notes::SPEC,
    routines::SPEC,
    sessions::SPEC,
    share::SPEC,
    terminal::SPEC,
    tools::SPEC,
    trace::SPEC,
    usage::SPEC,
    voice::SPEC,
];

/// The empty folder the head conductor runs in, beside `orchestra.json`.
const HEAD_FOLDER: &str = "orchestra-head";
/// Open sockets at once.
pub const MAX_SOCKETS: usize = 16;
const FILE_NAME: &str = "orchestra.json";
/// The page of the canvas in `dist/webview`; the folder's `index.html` is the Board as it was.
const CANVAS: &str = "canvas.html";
/// How long open requests get to finish after a shutdown is asked.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);
/// How long an idle Claude process stays, so a quick follow-up does not wait for a new start.
const IDLE: Duration = Duration::from_mins(10);
/// No inline script; inline style attributes place the nodes of the canvas.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; font-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// What the server starts from.
#[derive(Debug, Clone)]
pub struct Config {
    /// The port on 127.0.0.1; 0 takes a free one.
    pub port: u16,
    /// The home whose `.pixel-agents/orchestra.json` is used.
    pub home: PathBuf,
    /// The built page (`dist/orchestra`).
    pub static_dir: PathBuf,
    /// The page behind a read-only link to one conductor; always `dist/orchestra`.
    pub share_dir: PathBuf,
    /// The Claude Code program.
    pub claude: OsString,
    /// Arguments added to every Claude start; only the probes against a mock API use them.
    pub extra_args: Vec<String>,
    /// How long a Claude process may sit idle.
    pub idle: Duration,
    /// The omp program; `None` finds the installed one when a feature needs it.
    pub omp: Option<RunnerCommand>,
    /// The shell of the terminals; `None` finds the user's when one is opened.
    pub shell: Option<RunnerCommand>,
    /// Starts the app with the system; only the desktop app has it.
    pub start_with_system: Option<Arc<dyn StartWithSystem>>,
    /// Claude Code's own folder: `CLAUDE_CONFIG_DIR`, or `.claude` of the home.
    pub claude_home: PathBuf,
    /// Where herdr is reached; `None` never looks for it.
    pub herdr: Option<HerdrSettings>,
    /// The Board behind the page: with one, `static_dir` is `dist/webview` and its canvas the page.
    pub board: Option<BoardSettings>,
    /// Where speech is turned into text, and how its key is looked up.
    pub voice: pa_services::Settings,
}

impl Config {
    /// A free port and the `claude` on PATH.
    #[must_use]
    pub fn new(home: PathBuf, static_dir: PathBuf) -> Self {
        let claude_home = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map_or_else(|| home.join(".claude"), PathBuf::from);
        Self {
            claude_home,
            herdr: Some(HerdrSettings::default()),
            voice: pa_services::Settings::default(),
            port: 0,
            home,
            share_dir: static_dir.clone(),
            static_dir,
            claude: OsString::from("claude"),
            extra_args: Vec::new(),
            idle: IDLE,
            omp: None,
            shell: None,
            start_with_system: None,
            board: None,
        }
    }
}

/// A running server.
pub struct Running {
    /// The port it listens on.
    pub port: u16,
    /// The page's address with its token: whoever has it can run commands as the user.
    pub token_url: String,
    stop: watch::Sender<bool>,
    server: JoinHandle<io::Result<()>>,
    service: Arc<Service>,
    features: Arc<Registry>,
    board: Option<Arc<Board>>,
    door: door::Door,
}

struct Shared {
    token: String,
    hosts: BTreeSet<String>,
    seats: Arc<Semaphore>,
    service: Arc<Service>,
    features: Arc<Registry>,
    board: Option<Arc<Board>>,
    stop: watch::Receiver<bool>,
}

/// Starts the server.
///
/// # Errors
/// The port is taken, or the saved conductors cannot be read.
pub async fn serve(config: Config) -> io::Result<Running> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, config.port)).await?;
    let port = listener.local_addr()?.port();
    let token = random_uuid()?;
    let home = config.home.clone();
    let service = Service::start(ServiceConfig {
        file: config.home.join(SERVER_JSON_DIR).join(FILE_NAME),
        claude: config.claude.clone(),
        extra_args: config.extra_args.clone(),
        idle: config.idle,
        omp: omp::command(&config).map(|omp| OmpProgram {
            program: omp.file.into(),
            args: omp.args,
        }),
        sessions: Some(Arc::new(sessions::OnDisk {
            claude_home: config.claude_home.clone(),
        })),
    })
    .await?;
    service.keep_roles(config.home.join(".claude").join("agents"));
    // Without it the projects still work; they only have no head above them.
    let head = config.home.join(SERVER_JSON_DIR).join(HEAD_FOLDER);
    if let Err(error) = service.keep_head(head).await {
        eprintln!("[Orchestra] no head conductor: {error}");
    }
    let board = config
        .board
        .clone()
        .map(|settings| Arc::new(Board::new(config.home.clone(), settings)));
    let mut pages = Router::new().fallback_service(ServeDir::new(&config.static_dir));
    if board.is_some() {
        let canvas = ServeFile::new(config.static_dir.join(CANVAS));
        pages = relay::routes().route_service("/", canvas).merge(pages);
    }
    let features = Arc::new(Registry::new(
        FEATURES.into(),
        Context {
            config,
            service: Arc::clone(&service),
        },
    ));
    service.keep_screens(Arc::new(registry::Doorway(Arc::downgrade(&features))));
    features.resume(machines::plans::SPEC.name);
    features.resume(routines::SPEC.name);
    tokio::spawn(cleanup::keep_tidy(Arc::downgrade(&service)));
    let (stop, stopped) = watch::channel(false);
    let shared = Arc::new(Shared {
        token: token.clone(),
        hosts: auth::privileged_hostnames("127.0.0.1", &[]),
        seats: Arc::new(Semaphore::new(MAX_SOCKETS)),
        service: Arc::clone(&service),
        features: Arc::clone(&features),
        board: board.clone(),
        stop: stopped.clone(),
    });
    let secret = pa_os::system::random_uuid()?;
    service.offer_mail(&format!("http://127.0.0.1:{port}/mcp/mail"), &secret);
    let mail = mailbox::Mail {
        service: Arc::clone(&service),
        secret: secret.into(),
    };
    let mail = Router::new()
        .route("/mcp/mail/{id}", axum::routing::post(mailbox::route))
        .with_state(mail);
    let router = Router::new()
        .route("/api/health", get(health))
        .route("/ws/orchestra", get(socket::route))
        .route(pages::ROUTE, get(pages::route))
        .route(pages::ALONE, get(pages::alone))
        .merge(pages)
        .layer(middleware::from_fn_with_state(Arc::clone(&shared), guard))
        .with_state(shared)
        // Its own door: a secret only the programs started here know.
        .merge(mail);
    let server = axum::serve(listener, router).with_graceful_shutdown(asked(stopped));
    // Last: whoever finds the file finds a server that answers.
    let door = door::Door::open(&home, port, &token);
    Ok(Running {
        door,
        port,
        token_url: format!("http://127.0.0.1:{port}/?token={token}"),
        stop,
        server: tokio::spawn(server.into_future()),
        service,
        features,
        board,
    })
}

impl Running {
    /// The conductors, for the app around the server.
    #[must_use]
    pub fn service(&self) -> &Arc<Service> {
        &self.service
    }

    /// The Board behind the page, if the app has one. [`Self::shutdown`] leaves it running.
    #[must_use]
    pub fn board(&self) -> Option<&Arc<Board>> {
        self.board.as_ref()
    }

    /// Ends the sockets, the features and the Claude processes, saves, and frees the port.
    pub async fn shutdown(mut self) {
        self.door.close();
        let _ = self.stop.send(true);
        self.features.shutdown().await;
        self.service.shutdown().await;
        if tokio::time::timeout(SHUTDOWN_GRACE, &mut self.server)
            .await
            .is_err()
        {
            self.server.abort();
            let _ = self.server.await;
        }
    }
}

/// Resolves when the shutdown is asked, or its handle is gone.
async fn asked(mut stop: watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// Every answer: only under a loopback name (DNS rebinding), with the page's policy.
async fn guard(State(shared): State<Arc<Shared>>, request: Request, next: Next) -> Response {
    let host = auth::normalize_hostname(text(request.headers(), &header::HOST));
    let policy = pages::policy(request.uri().path(), POLICY);
    let mut response = if host.is_some_and(|name| shared.hosts.contains(&name)) {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    // The Board may say more ("no-store" on a link and its page).
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-cache"));
    response
}

async fn health() -> Response {
    let json = [(header::CONTENT_TYPE, "application/json")];
    (json, r#"{"status":"ok"}"#).into_response()
}
