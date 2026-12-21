//! The owner half of the follower channel: `createCompanyHostDispatcher` and
//! `OwnerEventRegistry` of `server/src/company/workspaceCompanyHost.ts` (400-910).
//!
//! The broker has proved which process speaks; this decides what it may ask for. A request
//! must name a command of [`COMMANDS`], carry the privilege proof (`privileged: true` and a
//! client id, checked before the body is read) and, for a command that changes state or takes
//! a control lease, the execution consent. Bodies are bounded as Node bounds them. The
//! commands then run on the same Rust paths the `/ws` dispatcher uses ([`core::run`]), and a
//! refusal crosses the pipe with a `company_` prefix (Node's `withCompanyCode`).
//!
//! Events: the broker is request/response, so a follower drains a bounded per-subscriber
//! buffer. Board-wide frames go to every subscriber; terminal frames only to the viewer that
//! holds the session's claim; the oldest entries drop first and the drop count travels with
//! the drain.
//!
//! Scope: one [`Host`] per owned folder (Node: per `WorkspaceCompanyHost`); its subscribers
//! and viewer claims per host; nothing per socket or per Node generation.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value, json};

use crate::company::broker::MAX_FRAME_BYTES;
use crate::company::core::{self, Env};
use crate::company::error::Failure;
use crate::company::folder::Folder;

/// `COMPANY_HOST_COMMANDS` (`companyFollowerProxy.ts`): every name the channel serves.
pub const COMMANDS: [&str; 21] = [
    "company.snapshot",
    "company.modelCatalog",
    "company.prompt.submit",
    "company.contract.decide",
    "company.question.answer",
    "company.session.control",
    "company.session.parkSquad",
    "company.session.rename",
    "company.prompt.cancel",
    "company.omp.sessions",
    "company.session.resume",
    "company.chat.new",
    "company.session.info",
    "company.settings.update",
    "terminal.attach",
    "terminal.write",
    "terminal.resize",
    "terminal.detach",
    "company.events.subscribe",
    "company.events.drain",
    "company.events.unsubscribe",
];
/// `COMPANY_HOST_MUTATING_COMMANDS`: these also need `executionAllowed: true`.
const MUTATING: [&str; 13] = [
    "company.prompt.submit",
    "company.prompt.cancel",
    "company.contract.decide",
    "company.question.answer",
    "company.session.control",
    "company.session.rename",
    "company.session.resume",
    "company.chat.new",
    "company.settings.update",
    "terminal.attach",
    "terminal.write",
    "terminal.resize",
    "terminal.detach",
];
/// `COMPANY_HOST_MAX_SUBSCRIBERS`.
pub const MAX_SUBSCRIBERS: usize = 8;
/// `COMPANY_HOST_MAX_PENDING_MESSAGES`.
pub const MAX_PENDING_MESSAGES: usize = 256;
/// `COMPANY_HOST_MAX_PENDING_BYTES`.
pub const MAX_PENDING_BYTES: usize = MAX_FRAME_BYTES / 2;
/// `COMPANY_HOST_MAX_MESSAGE_BYTES`.
pub const MAX_MESSAGE_BYTES: usize = MAX_FRAME_BYTES / 8;
/// `COMPANY_HOST_DRAIN_LIMIT`.
pub const DRAIN_LIMIT: usize = 32;
/// `COMPANY_MAX_RETAINED_SESSIONS`: sessions one subscriber may view at once.
const MAX_RETAINED_SESSIONS: usize = 10;
const MAX_ID: usize = 128;
const MAX_NOTE: usize = 4_096;
const MAX_FILE_PATH: usize = 4_096;
const MAX_DIMENSION: f64 = 1_000.0;
/// `COMPANY_SESSION_NAME_MAX_LENGTH`.
const SESSION_NAME_MAX: usize = 60;
/// `COMPANY_TERMINAL_INPUT_MAX_BYTES` (Node bounds it as a string length).
const TERMINAL_INPUT_MAX: usize = 8 * 1024;
/// `COMPANY_HOST_TERMINAL_MESSAGE_TYPES`: viewer-scoped traffic.
const TERMINAL_TYPES: [&str; 3] = ["terminalSnapshot", "terminalData", "terminalClosed"];
const ROLES: [&str; 6] = ["director", "advisor", "worker", "qa", "judge", "chat"];
const SESSION_ACTIONS: [&str; 7] = [
    "pause",
    "resume",
    "kill",
    "restart",
    "archive",
    "interrupt",
    "delete",
];
const CONTRACT_DECISIONS: [&str; 2] = ["approve", "reject"];
const DELIVERIES: [&str; 3] = ["prompt", "steer", "follow_up"];
const QUESTION_DECISIONS: [&str; 2] = ["approve_once", "reject"];
/// The request id the `/ws` path answers on; the broker reply carries none of it.
const RID: &str = "company-host";

/// A refusal code that crosses the broker (`company_*`).
pub type Code = String;

fn code(key: &str) -> Code {
    format!("company_{key}")
}

/// `withCompanyCode`: a refusal keeps its own code, prefixed so the broker forwards it.
fn company_code(failure: Failure) -> Code {
    if failure.code.starts_with("company_") {
        failure.code
    } else {
        code(&failure.code)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn session_key(session_id: &str, run_epoch: f64) -> String {
    format!("{session_id}:{}", js_number(run_epoch))
}

/// JS `String(n)` for the integers an epoch holds.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

/// Where a published frame goes.
enum Scope {
    /// Board-wide: every subscriber.
    Board,
    /// A terminal frame with no session: nobody.
    Nowhere,
    /// A terminal frame (`scopedSession`): the session's viewer.
    Session(String),
}

fn scope_of(message: &Value) -> Scope {
    let kind = message.get("type").and_then(Value::as_str);
    if !kind.is_some_and(|k| TERMINAL_TYPES.contains(&k)) {
        return Scope::Board;
    }
    let session = message.get("sessionId").and_then(Value::as_str);
    let epoch = message.get("runEpoch").and_then(Value::as_f64);
    session
        .zip(epoch)
        .map_or(Scope::Nowhere, |(s, e)| Scope::Session(session_key(s, e)))
}

struct Buffered {
    message: Value,
    bytes: usize,
}

struct Subscriber {
    client_id: String,
    sessions: HashSet<String>,
    buffer: VecDeque<Buffered>,
    bytes: usize,
    dropped: u64,
}

/// One session's viewer: a follower's subscriber lease, or the owner's own surface (`None`).
struct Claim {
    subscriber_lease: Option<String>,
    control_lease: Option<String>,
    /// Which claim this is: a failed attach gives the claim back only while it is still the one
    /// that attach took.
    token: u64,
}

/// `OwnerEventRegistry`: bounded per-subscriber buffers and the viewer claims.
#[derive(Default)]
pub struct OwnerEvents {
    subscribers: HashMap<String, Subscriber>,
    claims: HashMap<String, Claim>,
    /// The token of the last claim taken.
    last_token: u64,
}

impl OwnerEvents {
    /// `subscribe`: a new lease, or the same lease re-stating its client.
    ///
    /// # Errors
    /// `company_subscriber_limit` past [`MAX_SUBSCRIBERS`].
    pub fn subscribe(&mut self, lease: &str, client_id: &str) -> Result<(), Code> {
        if let Some(existing) = self.subscribers.get_mut(lease) {
            client_id.clone_into(&mut existing.client_id);
            return Ok(());
        }
        if self.subscribers.len() >= MAX_SUBSCRIBERS {
            return Err(code("subscriber_limit"));
        }
        let subscriber = Subscriber {
            client_id: client_id.to_owned(),
            sessions: HashSet::new(),
            buffer: VecDeque::new(),
            bytes: 0,
            dropped: 0,
        };
        self.subscribers.insert(lease.to_owned(), subscriber);
        Ok(())
    }

    /// `unsubscribe`: only the client that subscribed may leave (a lease id alone is a
    /// bearer token any nonce holder could guess).
    ///
    /// # Errors
    /// `company_privileged_required` for another client.
    pub fn unsubscribe(&mut self, lease: &str, client_id: &str) -> Result<(), Code> {
        let Some(subscriber) = self.subscribers.get(lease) else {
            return Ok(());
        };
        if subscriber.client_id != client_id {
            return Err(code("privileged_required"));
        }
        for key in &subscriber.sessions {
            if self
                .claims
                .get(key)
                .is_some_and(|c| c.subscriber_lease.as_deref() == Some(lease))
            {
                self.claims.remove(key);
            }
        }
        self.subscribers.remove(lease);
        Ok(())
    }

    /// `has`.
    #[must_use]
    pub fn has(&self, lease: &str) -> bool {
        self.subscribers.contains_key(lease)
    }

    /// `count`.
    #[must_use]
    pub fn count(&self) -> usize {
        self.subscribers.len()
    }

    /// `claimRemoteSession`: the follower's viewer claim, before the PTY sends anything; its
    /// token.
    ///
    /// # Errors
    /// `company_drain_lease_unknown`; `company_command_invalid` past the retained sessions.
    pub fn claim_remote(&mut self, lease: &str, key: &str) -> Result<u64, Code> {
        let subscriber = self
            .subscribers
            .get_mut(lease)
            .ok_or_else(|| code("drain_lease_unknown"))?;
        if !subscriber.sessions.contains(key) && subscriber.sessions.len() >= MAX_RETAINED_SESSIONS
        {
            return Err(code("command_invalid"));
        }
        subscriber.sessions.insert(key.to_owned());
        Ok(self.claim(key, Some(lease)))
    }

    /// `claimLocalSession`: the owner's surface takes the session from any follower; its token.
    pub fn claim_local(&mut self, key: &str) -> u64 {
        self.detach_from_subscriber(key);
        self.claim(key, None)
    }

    fn claim(&mut self, key: &str, subscriber_lease: Option<&str>) -> u64 {
        self.last_token += 1;
        self.claims.insert(
            key.to_owned(),
            Claim {
                subscriber_lease: subscriber_lease.map(str::to_owned),
                control_lease: None,
                token: self.last_token,
            },
        );
        self.last_token
    }

    /// `isLocallyViewed`.
    #[must_use]
    pub fn is_locally_viewed(&self, key: &str) -> bool {
        self.claims
            .get(key)
            .is_some_and(|c| c.subscriber_lease.is_none())
    }

    fn detach_from_subscriber(&mut self, key: &str) {
        let lease = self
            .claims
            .get(key)
            .and_then(|c| c.subscriber_lease.clone());
        if let Some(subscriber) = lease.and_then(|l| self.subscribers.get_mut(&l)) {
            subscriber.sessions.remove(key);
        }
    }

    /// `bindControlLease`: the attach that took claim `token` for `viewer` (a follower's subscriber
    /// lease, or the owner's surface: `None`) was granted `control_lease`. Grants arrive in the
    /// gateway's order, so the grantee holds the session's claim from here even when another
    /// attach claimed it meanwhile: the claim always names the viewer whose lease controls the PTY.
    pub fn bind_control_lease(
        &mut self,
        key: &str,
        token: u64,
        viewer: Option<&str>,
        control_lease: &str,
    ) {
        // No claim at all: the run ended (or its follower left) before this grant landed.
        let Some(current) = self.claims.get(key) else {
            return;
        };
        if current.token != token {
            // Checked before anything moves: a follower that left, or that has its retained
            // sessions full without this one, takes nothing and the current claim stays whole.
            if let Some(lease) = viewer {
                let eligible = self.subscribers.get(lease).is_some_and(|s| {
                    s.sessions.contains(key) || s.sessions.len() < MAX_RETAINED_SESSIONS
                });
                if !eligible {
                    return;
                }
            }
            self.detach_from_subscriber(key);
            if let Some(subscriber) = viewer.and_then(|lease| self.subscribers.get_mut(lease)) {
                subscriber.sessions.insert(key.to_owned());
            }
            self.claim(key, viewer);
        }
        if let Some(claim) = self.claims.get_mut(key) {
            claim.control_lease = Some(control_lease.to_owned());
        }
    }

    /// `controlsControlLease`.
    #[must_use]
    pub fn controls(&self, key: &str, control_lease: &str) -> bool {
        self.claims
            .get(key)
            .is_some_and(|c| c.control_lease.as_deref() == Some(control_lease))
    }

    /// `releaseSession`: drops the claim only for the control lease it carries.
    pub fn release(&mut self, key: &str, control_lease: &str) {
        if self.controls(key, control_lease) {
            self.drop_claim(key);
        }
    }

    /// `dropClaim` after a failed attach, for the claim `token` names.
    pub fn abandon(&mut self, key: &str, token: u64) {
        if self.claims.get(key).is_some_and(|c| c.token == token) {
            self.drop_claim(key);
        }
    }

    /// `dropClaim`.
    pub fn drop_claim(&mut self, key: &str) {
        if !self.claims.contains_key(key) {
            return;
        }
        self.detach_from_subscriber(key);
        self.claims.remove(key);
    }

    /// `drain`: up to `limit` (1..=[`DRAIN_LIMIT`]) messages of the lease.
    ///
    /// # Errors
    /// `company_drain_lease_unknown`; `company_privileged_required` for another client.
    pub fn drain(&mut self, lease: &str, client_id: &str, limit: usize) -> Result<Value, Code> {
        let subscriber = self
            .subscribers
            .get_mut(lease)
            .ok_or_else(|| code("drain_lease_unknown"))?;
        if subscriber.client_id != client_id {
            return Err(code("privileged_required"));
        }
        let take = limit.clamp(1, DRAIN_LIMIT).min(subscriber.buffer.len());
        let messages: Vec<Value> = subscriber
            .buffer
            .drain(..take)
            .map(|entry| {
                subscriber.bytes -= entry.bytes;
                entry.message
            })
            .collect();
        Ok(json!({
            "messages": messages,
            "dropped": subscriber.dropped,
            "pending": !subscriber.buffer.is_empty(),
        }))
    }

    /// `publish`: board-wide to every subscriber, terminal frames to the session's viewer.
    pub fn publish(&mut self, message: &Value) {
        match scope_of(message) {
            Scope::Board => {
                let bytes = serde_json::to_vec(message).map_or(usize::MAX, |b| b.len());
                for subscriber in self.subscribers.values_mut() {
                    enqueue(subscriber, message, bytes);
                }
            }
            // A terminal frame with no session has no viewer: dropped, never broadcast.
            Scope::Nowhere => {}
            Scope::Session(key) => {
                let viewer = self
                    .claims
                    .get(&key)
                    .and_then(|c| c.subscriber_lease.as_ref())
                    .and_then(|lease| self.subscribers.get_mut(lease));
                if let Some(viewer) = viewer {
                    let bytes = serde_json::to_vec(message).map_or(usize::MAX, |b| b.len());
                    enqueue(viewer, message, bytes);
                }
            }
        }
    }
}

/// `enqueue`: too big for one answer is dropped and counted; the oldest go first past the bounds.
fn enqueue(subscriber: &mut Subscriber, message: &Value, bytes: usize) {
    if bytes > MAX_MESSAGE_BYTES {
        subscriber.dropped += 1;
        return;
    }
    subscriber.buffer.push_back(Buffered {
        message: message.clone(),
        bytes,
    });
    subscriber.bytes += bytes;
    while subscriber.buffer.len() > MAX_PENDING_MESSAGES || subscriber.bytes > MAX_PENDING_BYTES {
        let Some(trimmed) = subscriber.buffer.pop_front() else {
            break;
        };
        subscriber.bytes -= trimmed.bytes;
        subscriber.dropped += 1;
    }
}

/// The owner's dispatcher and event fan-out of one folder.
#[derive(Default)]
pub struct Host {
    events: Mutex<OwnerEvents>,
    disposed: AtomicBool,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").finish_non_exhaustive()
    }
}

impl Host {
    /// The owner published `message` (Node's host `publish` hands it to `events.publish`).
    pub fn publish(&self, message: &Value) {
        lock(&self.events).publish(message);
    }

    /// How many follower subscriptions are open.
    #[must_use]
    pub fn subscribers(&self) -> usize {
        lock(&self.events).count()
    }

    /// The folder is closing: every later request answers `company_owner_unavailable`.
    pub fn dispose(&self) {
        self.disposed.store(true, Ordering::SeqCst);
    }

    /// One broker request (`params` untrusted): the command, the privilege proof, the
    /// execution consent of a mutation, then the bounded body (Node's order).
    ///
    /// # Errors
    /// The `company_*` code the broker carries back.
    pub async fn answer(
        &self,
        folder: &Folder,
        env: Env<'_>,
        command: &str,
        params: &Value,
    ) -> Result<Value, Code> {
        if !COMMANDS.contains(&command) {
            return Err(code("command_unknown"));
        }
        let (body, client) = principal(params)?;
        if self.disposed.load(Ordering::SeqCst) {
            return Err(code("owner_unavailable"));
        }
        if MUTATING.contains(&command) && body.get("executionAllowed") != Some(&Value::Bool(true)) {
            return Err(code("execution_forbidden"));
        }
        match command {
            "company.events.subscribe" | "company.events.drain" | "company.events.unsubscribe" => {
                self.events(command, body, client)
            }
            "terminal.attach" | "terminal.write" | "terminal.resize" | "terminal.detach" => {
                self.terminal(folder, command, body).await
            }
            "company.snapshot" => snapshot(folder, body),
            "company.prompt.submit" => submit(folder, env, body).await,
            "company.chat.new" => open_chat(folder, env, body).await,
            "company.session.parkSquad" => {
                let id = bounded(body, "id", MAX_ID)?;
                let parked = crate::company::sweep::park_squad_session(folder, id).await;
                Ok(json!({ "parked": parked }))
            }
            _ => coordinate(folder, env, command, body).await,
        }
    }

    fn events(
        &self,
        command: &str,
        body: &Map<String, Value>,
        client: &str,
    ) -> Result<Value, Code> {
        let lease = bounded(body, "leaseId", MAX_ID)?;
        let mut events = lock(&self.events);
        match command {
            "company.events.subscribe" => {
                events.subscribe(lease, client)?;
                Ok(json!({ "subscribed": true }))
            }
            "company.events.drain" => {
                let limit = integer(body, "limit")?;
                if limit == 0.0 {
                    return Err(code("drain_limit_invalid"));
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a non-negative integer, clamped to 32 by the drain"
                )]
                let limit = limit.min(1e9) as usize;
                events.drain(lease, client, limit)
            }
            _ => {
                events.unsubscribe(lease, client)?;
                Ok(Value::Null)
            }
        }
    }

    /// The terminal plane: a remote attach claims the session for the subscriber first; a
    /// write, resize or detach must present the control lease that attach was granted
    /// (`workspaceCompanyHost.ts` 826-880, the folder's [`crate::company::gateway::Gateway`]).
    async fn terminal(
        &self,
        folder: &Folder,
        command: &str,
        body: &Map<String, Value>,
    ) -> Result<Value, Code> {
        let session = bounded(body, "sessionId", MAX_ID)?;
        let epoch = integer(body, "runEpoch")?;
        let key = session_key(session, epoch);
        if command == "terminal.attach" {
            return self.attach(folder, body, session, epoch).await;
        }
        if command == "terminal.write" {
            bounded(body, "data", TERMINAL_INPUT_MAX)?;
        }
        let lease = bounded(body, "leaseId", MAX_ID)?;
        if !lock(&self.events).controls(&key, lease) {
            return Err(code("terminal_lease_denied"));
        }
        let gateway = &folder.terminal;
        match command {
            "terminal.write" => {
                let data = bounded(body, "data", TERMINAL_INPUT_MAX)?;
                gateway.write(folder, session, epoch, data, lease).await
            }
            "terminal.resize" => {
                let size = (
                    required_dimension(body, "cols")?,
                    required_dimension(body, "rows")?,
                );
                gateway.resize(folder, session, epoch, size, lease).await
            }
            _ => {
                // The viewer leaves; the run keeps going (Node's `releaseSession` after detach).
                gateway.detach(session, epoch, lease).map(|()| {
                    lock(&self.events).release(&key, lease);
                })
            }
        }
        .map_err(company_code)?;
        Ok(Value::Null)
    }

    async fn attach(
        &self,
        folder: &Folder,
        body: &Map<String, Value>,
        session: &str,
        epoch: f64,
    ) -> Result<Value, Code> {
        let size = (dimension(body, "cols")?, dimension(body, "rows")?);
        let lease = bounded(body, "leaseId", MAX_ID)?;
        let key = session_key(session, epoch);
        // Claim first: the attach reply and every frame after it belong to this viewer.
        let token = lock(&self.events).claim_remote(lease, &key)?;
        let granted = folder
            .terminal
            .attach(folder, session, epoch, size, |control| {
                lock(&self.events).bind_control_lease(&key, token, Some(lease), control);
            })
            .await;
        match granted {
            Ok(handle) => Ok(json!({
                "leaseId": handle.lease_id, "cols": handle.cols, "rows": handle.rows,
                "replay": { "seq": handle.seq, "data": handle.data },
            })),
            Err(failure) => {
                lock(&self.events).abandon(&key, token);
                Err(company_code(failure))
            }
        }
    }

    /// `claimLocalSession`: the owner's own surface takes the session before it attaches; the
    /// claim's token.
    pub fn claim_local(&self, session_id: &str, run_epoch: f64) -> u64 {
        lock(&self.events).claim_local(&session_key(session_id, run_epoch))
    }

    /// `bindControlLease`: the owner's surface was granted `lease` by the attach that took claim
    /// `token`; the session's claim is the owner's from here.
    pub fn bind_control_lease(&self, session_id: &str, run_epoch: f64, token: u64, lease: &str) {
        let key = session_key(session_id, run_epoch);
        lock(&self.events).bind_control_lease(&key, token, None, lease);
    }

    /// `dropClaim`: the attach that took the claim `token` failed; a claim taken since stays.
    pub fn abandon_claim(&self, session_id: &str, run_epoch: f64, token: u64) {
        lock(&self.events).abandon(&session_key(session_id, run_epoch), token);
    }

    /// `dropClaim`: the session's run is gone.
    pub fn drop_claim(&self, session_id: &str, run_epoch: f64) {
        lock(&self.events).drop_claim(&session_key(session_id, run_epoch));
    }

    /// Whether a frame goes to this board's own sockets rather than to followers
    /// (`workspaceCompanyHost.ts` 1101-1115): a terminal frame goes to the session's one viewer,
    /// the owner's surface when it holds the session, else the followers' fan-out; every other
    /// frame goes to both.
    #[must_use]
    pub fn route(&self, message: &Value) -> (bool, bool) {
        match scope_of(message) {
            Scope::Board => (true, true),
            Scope::Nowhere => (false, false),
            Scope::Session(key) => {
                let local = lock(&self.events).is_locally_viewed(&key);
                (local, !local)
            }
        }
    }

    /// `isLocallyViewed`: the owner's own surface holds the session.
    #[must_use]
    pub fn is_locally_viewed(&self, session_id: &str, run_epoch: f64) -> bool {
        lock(&self.events).is_locally_viewed(&session_key(session_id, run_epoch))
    }

    /// `releaseSession`: the owner's own surface detached with `control_lease`.
    pub fn release(&self, session_id: &str, run_epoch: f64, control_lease: &str) {
        lock(&self.events).release(&session_key(session_id, run_epoch), control_lease);
    }
}

/// `readPrincipal`: the proof is checked before the body is looked at.
fn principal(params: &Value) -> Result<(&Map<String, Value>, &str), Code> {
    let refused = || code("privileged_required");
    let body = params.as_object().ok_or_else(refused)?;
    if body.get("privileged") != Some(&Value::Bool(true)) {
        return Err(refused());
    }
    let client = body.get("clientId").and_then(Value::as_str);
    let client = client
        .filter(|c| !c.is_empty() && c.encode_utf16().count() <= MAX_ID)
        .ok_or_else(refused)?;
    // TRUST_BROKER_PEER_AUTHORITY: a peer that proved the nonce and stated both proofs.
    Ok((body, client))
}

/// `readBoundedString` (JS length: UTF-16 units).
fn bounded<'a>(body: &'a Map<String, Value>, key: &str, max: usize) -> Result<&'a str, Code> {
    body.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.encode_utf16().count() <= max)
        .ok_or_else(|| code("command_invalid"))
}

/// `readOptionalBoundedString`: absent is `None`; anything else must be bounded.
fn optional<'a>(
    body: &'a Map<String, Value>,
    key: &str,
    max: usize,
) -> Result<Option<&'a str>, Code> {
    if body.contains_key(key) {
        bounded(body, key, max).map(Some)
    } else {
        Ok(None)
    }
}

/// `readInteger`: a safe, non-negative integer.
fn integer(body: &Map<String, Value>, key: &str) -> Result<f64, Code> {
    body.get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && n.fract() == 0.0 && *n >= 0.0)
        .ok_or_else(|| code("command_invalid"))
}

fn object<'a>(body: &'a Map<String, Value>, key: &str) -> Result<&'a Map<String, Value>, Code> {
    body.get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| code("command_invalid"))
}

/// `readDimension`: absent keeps the binding's; else an integer from 1 to 1000.
fn dimension(body: &Map<String, Value>, key: &str) -> Result<Option<f64>, Code> {
    let Some(value) = body.get(key) else {
        return Ok(None);
    };
    value
        .as_f64()
        .filter(|n| n.fract() == 0.0 && (1.0..=MAX_DIMENSION).contains(n))
        .map(Some)
        .ok_or_else(|| code("command_invalid"))
}

/// `readRequiredDimension`: an integer from 1 to 1000.
fn required_dimension(body: &Map<String, Value>, key: &str) -> Result<u16, Code> {
    let value = dimension(body, key)?.ok_or_else(|| code("command_invalid"))?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an integer from 1 to 1000"
    )]
    Ok(value as u16)
}

/// One command on the `/ws` path of this engine, its first reply.
async fn ws(folder: &Folder, env: Env<'_>, kind: &str, mut msg: Value) -> Result<Value, Code> {
    msg["type"] = json!(kind);
    let empty = Map::new();
    let msg = msg.as_object().unwrap_or(&empty);
    let replies = core::run(kind, msg, Some(RID), folder, env)
        .await
        .map_err(company_code)?;
    replies
        .into_iter()
        .next()
        .ok_or_else(|| code("owner_protocol_error"))
}

fn snapshot(folder: &Folder, body: &Map<String, Value>) -> Result<Value, Code> {
    match body.get("includeDiagnostics") {
        // Diagnostics are not measured by this engine: the follower keeps its "never measured".
        None | Some(Value::Bool(_)) => Ok(json!({ "snapshot": folder.snapshot() })),
        Some(_) => Err(code("command_invalid")),
    }
}

fn prompt_ids(folder: &Folder) -> HashSet<String> {
    folder.store().state().prompts.keys().cloned().collect()
}

/// `company.prompt.submit`: `{ prompt }`, the stored prompt with the session that took it.
async fn submit(folder: &Folder, env: Env<'_>, body: &Map<String, Value>) -> Result<Value, Code> {
    let input = object(body, "input")?;
    let valid = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
    };
    let delivery = input.get("delivery").and_then(Value::as_str);
    if !valid("text") || !valid("requestId") || !delivery.is_some_and(|d| DELIVERIES.contains(&d)) {
        return Err(code("command_invalid"));
    }
    let before = prompt_ids(folder);
    let reply = ws(
        folder,
        env,
        "companyPromptSubmit",
        json!({ "prompt": input }),
    )
    .await?;
    let target = reply.get("sessionId").cloned().unwrap_or(Value::Null);
    // The prompt record keeps no request id: the one this call added, when it is unambiguous.
    let added: Vec<Value> = {
        let store = folder.store();
        let state = store.state();
        state
            .prompts
            .iter()
            .filter(|(id, _)| !before.contains(*id))
            .map(|(_, prompt)| crate::company::coordinator::to_json(prompt))
            .filter(|prompt| prompt["targetSessionId"] == target)
            .collect()
    };
    let prompt = match <[Value; 1]>::try_from(added) {
        Ok([prompt]) => prompt,
        Err(_) => json!({ "targetSessionId": target }),
    };
    Ok(json!({ "prompt": prompt }))
}

/// `company.chat.new` (`workspaceCompanyHost.ts:787-803`): a chat, or a squad session for a
/// role, optionally in the squad workstream the key names.
async fn open_chat(
    folder: &Folder,
    env: Env<'_>,
    body: &Map<String, Value>,
) -> Result<Value, Code> {
    let cwd = optional(body, "cwd", MAX_FILE_PATH)?;
    let role = match body.get("role") {
        None => None,
        Some(Value::String(role)) if ROLES.contains(&role.as_str()) => Some(role.as_str()),
        Some(_) => return Err(code("role_invalid")),
    };
    let workstream = optional(body, "workstreamKey", MAX_ID)?;
    // Only a squad may name its workstream; the key decides which parked session it reuses.
    if workstream.is_some_and(|key| !key.starts_with("squad:")) {
        return Err(code("command_invalid"));
    }
    let cwd = cwd.map(|c| folder_cwd(c, &folder.path)).transpose()?;
    let role = role.unwrap_or("chat");
    let id = crate::company::chat::open_chat(folder, env.dist_dir, None, cwd, role, workstream)
        .await
        .map_err(company_code)?;
    Ok(json!({ "sessionId": id }))
}

/// `resolveFolderCwd` (`folderScope.ts:160-175`).
fn folder_cwd(cwd: &str, root: &str) -> Result<String, Code> {
    crate::company::chat::resolve_folder_cwd(cwd, root).map_err(company_code)
}

/// The coordinator commands, each validated as Node's dispatcher does, then run on the
/// `/ws` path of this engine.
async fn coordinate(
    folder: &Folder,
    env: Env<'_>,
    command: &str,
    body: &Map<String, Value>,
) -> Result<Value, Code> {
    let (kind, msg) = match command {
        "company.modelCatalog" => ("companyModelCatalogRequest", json!({})),
        "company.omp.sessions" => ("companyOmpSessionsRequest", json!({})),
        "company.session.info" => {
            let id = bounded(body, "id", MAX_ID)?;
            ("companySessionInfoRequest", json!({ "sessionId": id }))
        }
        "company.contract.decide" => ("companyContractDecision", contract(body)?),
        "company.question.answer" => ("companyQuestionAnswer", json!({ "answer": answer(body)? })),
        "company.session.control" => {
            let id = bounded(body, "id", MAX_ID)?;
            let action = bounded(body, "action", MAX_ID)?;
            if !SESSION_ACTIONS.contains(&action) {
                return Err(code("command_invalid"));
            }
            let epoch = integer(body, "runEpoch")?;
            let msg = json!({ "sessionId": id, "action": action, "runEpoch": epoch });
            ("companySessionControl", msg)
        }
        "company.session.rename" => {
            let id = bounded(body, "id", MAX_ID)?;
            let name = bounded(body, "name", SESSION_NAME_MAX)?;
            (
                "companySessionRename",
                json!({ "sessionId": id, "name": name }),
            )
        }
        "company.prompt.cancel" => {
            let id = bounded(body, "promptId", MAX_ID)?;
            ("companyPromptCancel", json!({ "promptId": id }))
        }
        "company.session.resume" => {
            let file = bounded(body, "file", MAX_FILE_PATH)?;
            ("companySessionResume", json!({ "file": file }))
        }
        _ => (
            "companySettingsUpdate",
            json!({ "roleProfiles": profiles(body)? }),
        ),
    };
    let reply = ws(folder, env, kind, msg).await?;
    Ok(match command {
        "company.modelCatalog" => reply["entries"].clone(),
        "company.omp.sessions" => {
            json!({ "folder": reply["folder"], "sessions": reply["sessions"] })
        }
        "company.session.info" => reply["info"].clone(),
        "company.session.resume" => json!({ "sessionId": reply["sessionId"] }),
        _ => Value::Null,
    })
}

fn contract(body: &Map<String, Value>) -> Result<Value, Code> {
    let id = bounded(body, "id", MAX_ID)?;
    let revision = integer(body, "revision")?;
    let decision = bounded(body, "decision", MAX_ID)?;
    if !CONTRACT_DECISIONS.contains(&decision) {
        return Err(code("command_invalid"));
    }
    let mut msg = json!({ "contractId": id, "revision": revision, "decision": decision });
    if let Some(note) = optional(body, "note", MAX_NOTE)? {
        msg["note"] = json!(note);
    }
    Ok(msg)
}

fn answer(body: &Map<String, Value>) -> Result<&Map<String, Value>, Code> {
    let input = object(body, "input")?;
    let valid = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
    };
    let epoch = input
        .get("runEpoch")
        .and_then(Value::as_f64)
        .is_some_and(|n| n.is_finite() && n.fract() == 0.0);
    // `typeof answers === 'object' && answers !== null`: an array passes, as in Node.
    let answers = input
        .get("answers")
        .is_some_and(|a| a.is_object() || a.is_array());
    let decision = match input.get("decision") {
        None => true,
        Some(d) => d.as_str().is_some_and(|d| QUESTION_DECISIONS.contains(&d)),
    };
    if !valid("requestId") || !valid("questionId") || !epoch || !answers || !decision {
        return Err(code("command_invalid"));
    }
    Ok(input)
}

fn profiles(body: &Map<String, Value>) -> Result<&Map<String, Value>, Code> {
    let profiles = object(body, "roleProfiles")?;
    for (role, profile) in profiles {
        let length = role.encode_utf16().count();
        if length == 0 || length > MAX_ID || !profile.is_object() {
            return Err(code("command_invalid"));
        }
    }
    Ok(profiles)
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
