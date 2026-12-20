//! The `terminal` slice: the legacy terminal (`PtySessionManager`) (task 3.5a, design §12b.4.5).
//!
//! Stub kind H: Node mints the handle (`id` = the agent id, `serial` = one per `create`) and
//! returns its proxy at once; `terminal.create` spawns it here. Output comes back as the lossless
//! notification `terminal.data {id, serial, data, offset}` (`offset` = UTF-8 bytes sent so far,
//! the watermark of §12b.4.5), the end as `terminal.exit {id, serial, exitCode, error?}` (the one
//! frame that closes the handle). `create`, `write` and `resize` run in order per terminal id
//! (`Registry::with_ordered`); `dispose` runs at admission and drops that id's queue. Terminals
//! belong to the Node generation that created them: its close kills them, and a later frame of
//! that generation spawns nothing.

mod engine;

#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod service_tests;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use pa_rpc::{BoxFuture, Hub, Registry, RpcError, Service};
use serde_json::{Value, json};

use self::engine::{CreateSpec, Engine, Outlet};
use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "terminal";

/// How long `disposeAll` waits for the killed terminals to exit (Node's
/// `TERMINAL_KILL_GRACE_MS + TERMINAL_SHUTDOWN_SLACK_MS`).
const DISPOSE_ALL_BACKSTOP: Duration = Duration::from_millis(3_000);
/// How often `disposeAll` looks whether they exited.
const DISPOSE_ALL_POLL: Duration = Duration::from_millis(50);
/// Longest serial a stub may mint.
const SERIAL_MAX: usize = 64;

/// Set when the first call arrives: the marker the contract tests look for is printed once.
static ATTACHED: AtomicBool = AtomicBool::new(false);

/// Sends a terminal's frames to the Node generation that owns it, and to no other.
struct HubOutlet {
    hub: Hub,
    /// The runtime the output threads block on while the lossless budget is full.
    runtime: OnceLock<tokio::runtime::Handle>,
}

impl Outlet for HubOutlet {
    fn data(&self, generation: u64, frame: &Value) {
        if self.hub.generation() != Some(generation) {
            return;
        }
        let Some(runtime) = self.runtime.get() else {
            return;
        };
        // No deadline (§12b.2 Lossless): the PTY's output waits for room; a lost pipe ends the
        // wait, the bytes are lost and the stub sees the offset gap and fetches a snapshot.
        let _ = runtime.block_on(self.hub.notify_lossless("terminal.data", frame, None));
    }

    fn exit(&self, generation: u64, frame: &Value) {
        if self.hub.generation() == Some(generation) {
            // Lost with a pipe blink: the stub asks `terminal.list` after the reconnect.
            let _ = self.hub.notify_lossless_close("terminal.exit", frame);
        }
    }

    fn log(&self, generation: u64, message: &str) {
        if self.hub.generation() == Some(generation) {
            self.hub
                .notify("terminal.log", &json!({ "message": message }));
        }
    }
}

/// The `terminal` service.
pub struct Terminal {
    hub: Hub,
    engine: Arc<Engine>,
    outlet: Arc<HubOutlet>,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal").finish_non_exhaustive()
    }
}

/// Forwards to the shared outlet, so the service keeps a handle on it.
struct SharedOutlet(Arc<HubOutlet>);

impl Outlet for SharedOutlet {
    fn data(&self, generation: u64, frame: &Value) {
        self.0.data(generation, frame);
    }

    fn exit(&self, generation: u64, frame: &Value) {
        self.0.exit(generation, frame);
    }

    fn log(&self, generation: u64, message: &str) {
        self.0.log(generation, message);
    }
}

/// Runs blocking work beside the runtime, never inside the RPC read loop or a call future
/// that a closing peer could abort.
fn detach(work: impl FnOnce() + Send + 'static) {
    if tokio::runtime::Handle::try_current().is_ok() {
        drop(tokio::task::spawn_blocking(work));
    } else {
        std::thread::spawn(work);
    }
}

fn invalid(what: &str) -> RpcError {
    RpcError::InvalidParams(format!("terminal: {what}"))
}

fn id_of(params: &Value) -> Result<i64, RpcError> {
    params["id"].as_i64().ok_or_else(|| invalid("id"))
}

fn serial_of(params: &Value) -> Result<String, RpcError> {
    params["serial"]
        .as_str()
        .filter(|serial| !serial.is_empty() && serial.len() <= SERIAL_MAX)
        .map(str::to_owned)
        .ok_or_else(|| invalid("serial"))
}

fn size_of(params: &Value, name: &str) -> Result<u16, RpcError> {
    params[name]
        .as_u64()
        .and_then(|value| u16::try_from(value).ok())
        .ok_or_else(|| invalid(name))
}

fn create_spec(params: &Value) -> Result<CreateSpec, RpcError> {
    let strings = |name: &str| -> Result<String, RpcError> {
        params[name]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| invalid(name))
    };
    let args = serde_json::from_value::<Vec<String>>(params["args"].clone())
        .map_err(|_| invalid("args"))?;
    let env = serde_json::from_value::<BTreeMap<String, String>>(params["env"].clone())
        .map_err(|_| invalid("env"))?;
    Ok(CreateSpec {
        id: id_of(params)?,
        serial: serial_of(params)?,
        file: strings("file")?,
        args,
        cwd: strings("cwd")?,
        env,
        cols: size_of(params, "cols")?,
        rows: size_of(params, "rows")?,
    })
}

/// The ordered key of a request: its terminal id for `create`, `write` and `resize`, so
/// input never overtakes the spawn or earlier input; nothing else is ordered.
pub(crate) fn order_key(method: &str, params: &Value) -> Option<String> {
    match method {
        "create" | "write" | "resize" => params["id"].as_i64().map(|id| id.to_string()),
        _ => None,
    }
}

impl Terminal {
    fn new(hub: Hub) -> Self {
        let outlet = Arc::new(HubOutlet {
            hub: hub.clone(),
            runtime: OnceLock::new(),
        });
        let engine = Arc::new(Engine::new(Box::new(SharedOutlet(Arc::clone(&outlet)))));
        Self {
            hub,
            engine,
            outlet,
        }
    }

    /// `create`: books the terminal in the synchronous part; the spawn runs on the blocking pool,
    /// started here so a peer that closes cannot abort it half-way (its own bookkeeping finishes).
    fn create(&self, generation: u64, params: &Value) -> BoxFuture<Result<Value, RpcError>> {
        let spec = match create_spec(params) {
            Ok(spec) => spec,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let ticket = match self.engine.reserve(generation, &spec) {
            Ok(ticket) => ticket,
            // Disposed while it waited in this id's queue: nothing runs, as a dropped create.
            Err(code) if code == engine::DISPOSED => return Box::pin(async { Ok(Value::Null) }),
            Err(code) => {
                return Box::pin(async move {
                    Err(RpcError::service(
                        "TerminalError",
                        Some(&code),
                        code.clone(),
                    ))
                });
            }
        };
        let engine = Arc::clone(&self.engine);
        let spawned = tokio::task::spawn_blocking(move || engine.spawn(&ticket, &spec));
        Box::pin(async move {
            match spawned.await {
                Ok(Ok(pid)) => Ok(json!({"pid": pid})),
                Ok(Err(message)) => Err(RpcError::service(
                    "TerminalError",
                    Some("terminal_spawn_failed"),
                    message,
                )),
                Err(_) => Err(RpcError::service(
                    "TerminalError",
                    Some("terminal_spawn_failed"),
                    "spawn ended early",
                )),
            }
        })
    }

    /// Runs `work` on the blocking pool, started in the synchronous part, and answers `null`.
    fn blocking(
        &self,
        work: impl FnOnce(&Engine) -> Value + Send + 'static,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let engine = Arc::clone(&self.engine);
        let task = tokio::task::spawn_blocking(move || work(&engine));
        Box::pin(async move { Ok(task.await.unwrap_or(Value::Null)) })
    }

    /// `dispose` of terminal `serial` of a known `generation`, without asking the hub which
    /// generation is connected: the fleet slice ends a cloud terminal Node never heard of even when
    /// the pipe just broke (task 3.5b). The kill runs on its own thread.
    pub(crate) fn dispose_of(&self, generation: u64, id: i64, serial: &str) {
        let mark = self.engine.dispose_mark(generation, id, serial);
        if mark.was_current {
            self.hub.drop_ordered(NAME, &id.to_string());
        }
        if let Some(key) = mark.kill {
            let engine = Arc::clone(&self.engine);
            detach(move || engine.kill(&key));
        }
    }

    fn dispose_all(&self, generation: u64) -> BoxFuture<Result<Value, RpcError>> {
        let marked = self.engine.dispose_all_mark(generation);
        for (key, id) in &marked {
            self.hub.drop_ordered(NAME, &id.to_string());
            let (engine, key) = (Arc::clone(&self.engine), key.clone());
            detach(move || engine.kill(&key));
        }
        let keys: Vec<String> = marked.into_iter().map(|(key, _)| key).collect();
        let engine = Arc::clone(&self.engine);
        Box::pin(async move {
            let deadline = Instant::now() + DISPOSE_ALL_BACKSTOP;
            while keys.iter().any(|key| engine.is_live(key)) && Instant::now() < deadline {
                tokio::time::sleep(DISPOSE_ALL_POLL).await;
            }
            Ok(Value::Null)
        })
    }

    fn route(
        &self,
        generation: u64,
        method: &str,
        params: &Value,
    ) -> BoxFuture<Result<Value, RpcError>> {
        let ready = |answer: Result<Value, RpcError>| -> BoxFuture<Result<Value, RpcError>> {
            Box::pin(async move { answer })
        };
        match method {
            "create" => self.create(generation, params),
            "write" => match (serial_of(params), params["data"].as_str()) {
                (Ok(serial), Some(data)) => {
                    let data = data.to_owned();
                    self.blocking(move |engine| {
                        engine.write(generation, &serial, &data);
                        Value::Null
                    })
                }
                _ => ready(Err(invalid("write"))),
            },
            "resize" => match (
                serial_of(params),
                size_of(params, "cols"),
                size_of(params, "rows"),
            ) {
                (Ok(serial), Ok(cols), Ok(rows)) => self.blocking(move |engine| {
                    engine.resize(generation, &serial, cols, rows);
                    Value::Null
                }),
                _ => ready(Err(invalid("resize"))),
            },
            "snapshot" => match serial_of(params) {
                Ok(serial) => self.blocking(move |engine| engine.snapshot(generation, &serial)),
                Err(error) => ready(Err(error)),
            },
            "dispose" => match (id_of(params), serial_of(params)) {
                (Ok(id), Ok(serial)) => {
                    self.dispose_of(generation, id, &serial);
                    ready(Ok(Value::Null))
                }
                _ => ready(Err(invalid("dispose"))),
            },
            "disposeAll" => self.dispose_all(generation),
            "list" => ready(Ok(self.engine.list(generation))),
            other => ready(Err(RpcError::MethodNotFound(format!("{NAME}.{other}")))),
        }
    }
}

impl Service for Terminal {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        if !ATTACHED.swap(true, Ordering::SeqCst) {
            println!("pa-services: {NAME} attached");
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let _ = self.outlet.runtime.set(runtime);
        }
        // Terminals belong to a Node generation: a peer that names none gets nothing spawned.
        let Some(generation) = self.hub.generation() else {
            return Box::pin(async { Err(RpcError::NotConnected) });
        };
        self.route(generation, method, &params)
    }
}

#[cfg(test)]
impl Terminal {
    /// For another slice's tests: the service on `hub`, outside any registry.
    pub(crate) fn for_tests(hub: Hub) -> Arc<Self> {
        Arc::new(Self::new(hub))
    }

    /// Spawns `file args` as terminal `id`/`serial` of `generation` straight in the engine.
    pub(crate) fn spawn_for_tests(
        &self,
        generation: u64,
        id: i64,
        serial: &str,
        file: String,
        args: Vec<String>,
    ) -> u32 {
        let spec = CreateSpec {
            id,
            serial: serial.to_owned(),
            file,
            args,
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            env: std::env::vars().collect(),
            cols: 80,
            rows: 24,
        };
        let ticket = self.engine.reserve(generation, &spec).expect("reserve");
        self.engine.spawn(&ticket, &spec).expect("spawn")
    }

    /// Whether `generation` still holds terminal `id` running (until its exit).
    pub(crate) fn is_live_for_tests(&self, generation: u64, id: i64) -> bool {
        self.engine.list(generation)["live"]
            .as_array()
            .is_some_and(|live| live.iter().any(|term| term["id"].as_i64() == Some(id)))
    }
}

/// Adds this slice's service to `registry` (the one registration path): ordered per terminal
/// id; an overflowing input queue ends that terminal with `terminal_input_overflow`; a closed
/// generation's terminals are killed.
#[must_use]
pub fn register(registry: Registry, handles: &mut SliceHandles) -> Registry {
    let terminal = Arc::new(Terminal::new(registry.hub()));
    // Published for the fleet slice, which opens cloud terminals here (design §12b.4.6).
    handles.insert(NAME, Arc::clone(&terminal));
    let engine = Arc::clone(&terminal.engine);
    handles.on_generation_closed(Box::new(move |generation| {
        // Refused at once; the kills run on their own thread, which the host's wait cannot cut.
        let keys = engine.close_mark(generation);
        let engine = Arc::clone(&engine);
        let (done, waited) = tokio::sync::oneshot::channel();
        detach(move || {
            for key in keys {
                engine.kill(&key);
            }
            let _ = done.send(());
        });
        Box::pin(async move {
            let _ = waited.await;
        })
    }));
    let (hub, engine) = (registry.hub(), Arc::clone(&terminal.engine));
    let on_overflow = Arc::new(move |key: &str| {
        let (Some(generation), Ok(id)) = (hub.generation(), key.parse::<i64>()) else {
            return;
        };
        let engine = Arc::clone(&engine);
        detach(move || engine.overflow(generation, id));
    });
    registry.with_ordered(NAME, terminal, order_key, on_overflow)
}
