//! View-only share links under `--engine rust` (task 3.10 c): a port of `server/src/share/`
//! (`shareStore.ts`, `handler.ts`, `targets.ts` and the viewer half of `shareRoutes.ts`).
//!
//! A link is a random token naming one target; whoever holds it may watch that terminal and
//! nothing else. Only cloud terminals of this board and herdr panes can be shared: a board-run omp
//! session needs the coordinator's `peek`, which this engine does not run, so it is refused
//! as Node refuses a session without a terminal.
//!
//! Scope: one [`Shares`] per board process (links live in memory only; a restart ends them);
//! viewers per link (at most [`MAX_VIEWERS`]); one herdr feed per viewer socket.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::company::services::{Mirror, Services};
use crate::terminals::{Frame, Terminals, VIEWER_QUEUE};

/// `SHARE_DEFAULT_TTL_MS`.
const DEFAULT_TTL_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
/// `SHARE_MIN_TTL_MS`.
const MIN_TTL_MS: f64 = 60.0 * 1000.0;
/// `SHARE_MAX_TTL_MS`.
const MAX_TTL_MS: f64 = 7.0 * 24.0 * 60.0 * 60.0 * 1000.0;
/// `SHARE_MAX_ACTIVE`: each link is an open door, so the number stays small.
pub const MAX_ACTIVE: usize = 20;
/// `SHARE_MAX_VIEWERS`.
pub const MAX_VIEWERS: usize = 8;
/// 18 random bytes: 144 bits, 24 url-safe characters.
const TOKEN_BYTES: usize = 18;
/// How often expired links are ended even when nobody asks for them.
const SWEEP_INTERVAL: Duration = Duration::from_secs(30);
const MS_PER_MINUTE: f64 = 60_000.0;
const MAX_LABEL_CHARS: usize = 200;
const MAX_REF_CHARS: usize = 200;
const FALLBACK_REQUEST_ID: &str = "00000000-0000-4000-8000-000000000000";
/// `FLEET_TERMINAL_ID_BASE`: ids above it are cloud terminals.
const FLEET_TERMINAL_ID_BASE: i64 = 900_000_000;

/// `SHARE_REASON_READ_ONLY`.
pub const REASON_READ_ONLY: &str = "Kết nối chỉ đọc không được phép share session.";
/// `SHARE_REASON_BAD_INPUT`.
pub const REASON_BAD_INPUT: &str = "Yêu cầu share không hợp lệ.";
/// `SHARE_REASON_NO_LINK`.
pub const REASON_NO_LINK: &str = "Link này đã hết hạn hoặc không tồn tại.";
/// `SHARE_REASON_NOT_CLOUD`.
pub const REASON_NOT_CLOUD: &str = "Chỉ share được phiên cloud, phiên omp của board hoặc pane herdr, không share terminal của máy này.";
/// `SHARE_REASON_NO_TERMINAL`.
pub const REASON_NO_TERMINAL: &str = "Phiên này không còn chạy nên không share được.";

/// `WS_CLOSE_NO_SESSION`.
pub const WS_CLOSE_NO_SESSION: u16 = 4004;
/// `WS_CLOSE_SHARE_UNKNOWN`.
pub const WS_CLOSE_SHARE_UNKNOWN: u16 = 4404;
/// `WS_CLOSE_SHARE_ENDED`.
pub const WS_CLOSE_SHARE_ENDED: u16 = 4410;
/// `WS_CLOSE_SHARE_FULL`.
pub const WS_CLOSE_SHARE_FULL: u16 = 4429;

/// A herdr screen watch lapses 30 s after its last renewal.
const HERDR_WATCH_RENEW: Duration = Duration::from_secs(10);
/// At most one repaint per viewer this often.
const HERDR_REPAINT_MIN_INTERVAL: Duration = Duration::from_millis(500);
const HERDR_SNAPSHOT_LINES: u64 = 200;
const HERDR_COLS: (usize, usize) = (120, 400);
const HERDR_ROWS: (usize, usize) = (24, 300);
/// Clear the screen and scrollback, then home the cursor.
const REPAINT: &str = "\x1b[2J\x1b[3J\x1b[H";
const CALL_DEADLINE: Duration = Duration::from_secs(30);

/// What a link shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A cloud tmux session's terminal on this board.
    Cloud(i64),
    /// A board-run omp session.
    Company(String),
    /// A herdr pane.
    Herdr(String),
}

impl Target {
    fn kind(&self) -> &'static str {
        match self {
            Self::Cloud(_) => "cloud",
            Self::Company(_) => "company",
            Self::Herdr(_) => "herdr",
        }
    }
}

/// One live link.
#[derive(Debug, Clone)]
struct Share {
    token: String,
    target: Target,
    label: String,
    created_at: u64,
    expires_at: u64,
}

impl Share {
    fn info(&self) -> Value {
        json!({
            "token": self.token, "kind": self.target.kind(), "label": self.label,
            "createdAt": self.created_at, "expiresAt": self.expires_at,
        })
    }
}

struct Watcher {
    id: u64,
    ended: oneshot::Sender<()>,
}

/// A herdr viewer's events: a new screen, or the pane's presence.
enum HerdrEvent {
    Screen(String),
    Gone,
}

#[derive(Default)]
struct State {
    shares: HashMap<String, Share>,
    viewers: HashMap<String, Vec<Watcher>>,
    herdr: HashMap<String, Vec<(u64, mpsc::UnboundedSender<HerdrEvent>)>>,
}

/// The share links of this board.
pub struct Shares {
    state: Mutex<State>,
    terminals: Arc<Terminals>,
    services: Arc<Services>,
    herdr: Mirror,
    now: Box<dyn Fn() -> u64 + Send + Sync>,
    ids: AtomicU64,
}

impl std::fmt::Debug for Shares {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shares").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn new_token() -> Option<String> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).ok()?;
    Some(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// Why a viewer socket is turned away: its close code and reason.
pub type Refused = (u16, &'static str);

/// An admitted viewer: its frames (screen first), and a signal when the link ends.
pub struct Viewer {
    /// Frames for the socket.
    pub frames: mpsc::Receiver<Frame>,
    /// Resolves when the link is revoked or expires.
    pub ended: oneshot::Receiver<()>,
    _seat: Seat,
}

/// Frees the viewer's seat on the link when the socket goes.
struct Seat {
    shares: Weak<Shares>,
    token: String,
    id: u64,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let Some(shares) = self.shares.upgrade() else {
            return;
        };
        let mut state = lock(&shares.state);
        if let Some(watching) = state.viewers.get_mut(&self.token) {
            watching.retain(|w| w.id != self.id);
            if watching.is_empty() {
                state.viewers.remove(&self.token);
            }
        }
    }
}

impl Shares {
    /// The links of a board, with the sweeper and the herdr routes running.
    #[must_use]
    pub fn new(terminals: Arc<Terminals>, services: Arc<Services>, herdr: Mirror) -> Arc<Self> {
        let shares = Self::with_clock(terminals, services, herdr, Box::new(now_ms));
        let sweeper = Arc::downgrade(&shares);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(SWEEP_INTERVAL);
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(shares) = sweeper.upgrade() else {
                    return;
                };
                shares.sweep();
            }
        });
        shares
    }

    fn with_clock(
        terminals: Arc<Terminals>,
        services: Arc<Services>,
        herdr: Mirror,
        now: Box<dyn Fn() -> u64 + Send + Sync>,
    ) -> Arc<Self> {
        let shares = Arc::new(Self {
            state: Mutex::default(),
            terminals,
            services,
            herdr,
            now,
            ids: AtomicU64::new(1),
        });
        let screens = Arc::downgrade(&shares);
        shares.services.on(
            "herdr.screen",
            Arc::new(move |message: &Value| {
                if let (Some(shares), Some(pane), Some(text)) = (
                    screens.upgrade(),
                    message["paneId"].as_str(),
                    message["text"].as_str(),
                ) {
                    shares.to_herdr(pane, |_| Some(HerdrEvent::Screen(text.to_owned())));
                }
            }),
        );
        let agents = Arc::downgrade(&shares);
        shares.services.on(
            "herdr.agents",
            Arc::new(move |message: &Value| {
                if let Some(shares) = agents.upgrade() {
                    let present = panes(message);
                    shares.to_all_herdr(|pane| {
                        (!present.iter().any(|p| p == pane)).then_some(HerdrEvent::Gone)
                    });
                }
            }),
        );
        shares
    }

    fn to_herdr(&self, pane: &str, event: impl Fn(&str) -> Option<HerdrEvent>) {
        let mut state = lock(&self.state);
        if let Some(viewers) = state.herdr.get_mut(pane) {
            viewers.retain(|(_, tx)| event(pane).is_none_or(|e| tx.send(e).is_ok()));
        }
    }

    fn to_all_herdr(&self, event: impl Fn(&str) -> Option<HerdrEvent>) {
        let mut state = lock(&self.state);
        for (pane, viewers) in &mut state.herdr {
            viewers.retain(|(_, tx)| event(pane).is_none_or(|e| tx.send(e).is_ok()));
        }
        state.herdr.retain(|_, viewers| !viewers.is_empty());
    }

    fn end(state: &mut State, token: &str) {
        state.shares.remove(token);
        for watcher in state.viewers.remove(token).unwrap_or_default() {
            let _ = watcher.ended.send(());
        }
    }

    /// Ends every link past its deadline.
    pub fn sweep(&self) {
        let now = (self.now)();
        let mut state = lock(&self.state);
        let expired: Vec<String> = state
            .shares
            .values()
            .filter(|s| s.expires_at <= now)
            .map(|s| s.token.clone())
            .collect();
        for token in expired {
            Self::end(&mut state, &token);
        }
    }

    /// The live link of `token` (an expired one is ended here and reads as absent).
    fn get(&self, token: &str) -> Option<Share> {
        let now = (self.now)();
        let mut state = lock(&self.state);
        let share = state.shares.get(token)?.clone();
        if share.expires_at <= now {
            Self::end(&mut state, token);
            return None;
        }
        Some(share)
    }

    /// The label of a live link (the viewer page's title).
    #[must_use]
    pub fn label(&self, token: &str) -> Option<String> {
        self.get(token).map(|s| s.label)
    }

    fn list(&self) -> Vec<Value> {
        self.sweep();
        let state = lock(&self.state);
        let mut shares: Vec<&Share> = state.shares.values().collect();
        shares.sort_by_key(|s| std::cmp::Reverse(s.created_at));
        shares.into_iter().map(Share::info).collect()
    }

    /// One share command (`handleShareMessage`); `None` for any other type.
    #[must_use]
    pub fn handle(&self, msg: &Map<String, Value>, privileged: bool) -> Option<Value> {
        let kind = msg.get("type").and_then(Value::as_str)?;
        if !matches!(kind, "shareCreate" | "shareRevoke" | "shareListRequest") {
            return None;
        }
        let request_id = msg
            .get("requestId")
            .and_then(Value::as_str)
            .unwrap_or(FALLBACK_REQUEST_ID);
        let outcome = if !privileged {
            Err(REASON_READ_ONLY.to_owned())
        } else if kind == "shareListRequest" {
            Ok(None)
        } else if kind == "shareRevoke" {
            self.revoke(msg.get("token"))
        } else {
            self.create(msg).map(Some)
        };
        // A refused command still reports the links as they stand, except to a read-only socket.
        let shares = if privileged { self.list() } else { Vec::new() };
        let mut reply = json!({ "type": "shareResult", "requestId": request_id, "ok": outcome.is_ok(), "shares": shares });
        match outcome {
            Ok(Some(token)) => reply["token"] = json!(token),
            Ok(None) => {}
            Err(reason) => reply["reason"] = json!(reason),
        }
        Some(reply)
    }

    fn revoke(&self, token: Option<&Value>) -> Result<Option<String>, String> {
        let Some(token) = token.and_then(Value::as_str) else {
            return Err(REASON_BAD_INPUT.to_owned());
        };
        let mut state = lock(&self.state);
        if !state.shares.contains_key(token) {
            return Err(REASON_NO_LINK.to_owned());
        }
        Self::end(&mut state, token);
        Ok(None)
    }

    fn create(&self, msg: &Map<String, Value>) -> Result<String, String> {
        let label = msg
            .get("label")
            .and_then(Value::as_str)
            .map_or("", str::trim);
        let ttl = msg.get("ttlMinutes");
        let ttl_minutes = match ttl {
            None => None,
            Some(value) => match value.as_f64() {
                Some(m) if m.is_finite() && m > 0.0 => Some(m),
                _ => return Err(REASON_BAD_INPUT.to_owned()),
            },
        };
        let Some(target) = parse_target(msg) else {
            return Err(REASON_BAD_INPUT.to_owned());
        };
        // JS length counts UTF-16 units.
        if label.is_empty() || label.encode_utf16().count() > MAX_LABEL_CHARS {
            return Err(REASON_BAD_INPUT.to_owned());
        }
        if let Some(refusal) = self.refusal(&target) {
            return Err(refusal.to_owned());
        }
        self.sweep();
        let mut state = lock(&self.state);
        if state.shares.len() >= MAX_ACTIVE {
            return Err(format!(
                "Đã có {MAX_ACTIVE} link đang share: hãy dừng bớt một link rồi thử lại."
            ));
        }
        let token = new_token().ok_or_else(|| REASON_BAD_INPUT.to_owned())?;
        let ttl_ms = ttl_minutes
            .map_or(DEFAULT_TTL_MS, |m| m * MS_PER_MINUTE)
            .clamp(MIN_TTL_MS, MAX_TTL_MS);
        let created_at = (self.now)();
        // The clamp keeps it within 7 days, far inside u64.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let expires_at = created_at + ttl_ms as u64;
        state.shares.insert(
            token.clone(),
            Share {
                token: token.clone(),
                target,
                label: label.to_owned(),
                created_at,
                expires_at,
            },
        );
        Ok(token)
    }

    fn herdr_has(&self, pane: &str) -> bool {
        let roster = crate::company::p2::herdr_roster(&self.herdr);
        panes(&roster).iter().any(|p| p == pane)
    }

    /// Why `target` cannot be shared now (`targets.refusal`).
    fn refusal(&self, target: &Target) -> Option<&'static str> {
        match target {
            Target::Cloud(id) if *id <= FLEET_TERMINAL_ID_BASE => Some(REASON_NOT_CLOUD),
            Target::Cloud(id) => (!self.terminals.has(*id)).then_some(REASON_NO_TERMINAL),
            Target::Company(_) => Some(REASON_NO_TERMINAL),
            Target::Herdr(pane) => (!self.herdr_has(pane)).then_some(REASON_NO_TERMINAL),
        }
    }

    /// Admits a viewer of `token` (`/share-ws/:token`), or says why not.
    ///
    /// # Errors
    /// The close code and reason: unknown link, no terminal behind it, or too many viewers.
    pub async fn open(self: &Arc<Self>, token: &str) -> Result<Viewer, Refused> {
        let share = self
            .get(token)
            .ok_or((WS_CLOSE_SHARE_UNKNOWN, "unknown link"))?;
        // The feed first, then the seat, as Node (`feedFor` before the viewer cap).
        let session = match &share.target {
            Target::Cloud(terminal) if *terminal > FLEET_TERMINAL_ID_BASE => Some(
                self.terminals
                    .get(*terminal)
                    .ok_or((WS_CLOSE_NO_SESSION, "no terminal"))?,
            ),
            Target::Herdr(pane) if self.herdr_has(pane) => None,
            _ => return Err((WS_CLOSE_NO_SESSION, "no terminal")),
        };
        let (ended_tx, ended) = oneshot::channel();
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        {
            // Still there under the lock that seats: a revoke or expiry either came before this
            // (unknown link) or comes after (it ends this viewer too), never in between.
            let now = (self.now)();
            let mut state = lock(&self.state);
            match state.shares.get(token) {
                Some(live) if live.expires_at > now => {}
                Some(_) => {
                    Self::end(&mut state, token);
                    return Err((WS_CLOSE_SHARE_UNKNOWN, "unknown link"));
                }
                None => return Err((WS_CLOSE_SHARE_UNKNOWN, "unknown link")),
            }
            let watching = state.viewers.entry(token.to_owned()).or_default();
            if watching.len() >= MAX_VIEWERS {
                return Err((WS_CLOSE_SHARE_FULL, "too many viewers"));
            }
            watching.push(Watcher {
                id,
                ended: ended_tx,
            });
        }
        let seat = Seat {
            shares: Arc::downgrade(self),
            token: token.to_owned(),
            id,
        };
        let frames = match (session, &share.target) {
            (Some(session), _) => session.attach().await,
            (None, Target::Herdr(pane)) => self.herdr_feed(pane, id),
            (None, _) => return Err((WS_CLOSE_NO_SESSION, "no terminal")),
        };
        Ok(Viewer {
            frames,
            ended,
            _seat: seat,
        })
    }

    /// A herdr pane as a terminal: its screen text, repainted on every change (throttled).
    fn herdr_feed(self: &Arc<Self>, pane: &str, id: u64) -> mpsc::Receiver<Frame> {
        let (events_tx, events) = mpsc::unbounded_channel();
        lock(&self.state)
            .herdr
            .entry(pane.to_owned())
            .or_default()
            .push((id, events_tx));
        let (tx, rx) = mpsc::channel(VIEWER_QUEUE);
        let shares = Arc::clone(self);
        let pane = pane.to_owned();
        tokio::spawn(async move {
            shares.run_herdr_feed(&pane, events, tx).await;
            let mut state = lock(&shares.state);
            if let Some(viewers) = state.herdr.get_mut(&pane) {
                viewers.retain(|(viewer, _)| *viewer != id);
                if viewers.is_empty() {
                    state.herdr.remove(&pane);
                }
            }
        });
        rx
    }

    fn watch(&self, pane: &str) {
        let services = Arc::clone(&self.services);
        let params = json!([pane, true]);
        tokio::spawn(async move {
            let _ = services.call("herdr.watch", params, CALL_DEADLINE).await;
        });
    }

    async fn run_herdr_feed(
        &self,
        pane: &str,
        mut events: mpsc::UnboundedReceiver<HerdrEvent>,
        tx: mpsc::Sender<Frame>,
    ) {
        self.watch(pane);
        let screen = self
            .services
            .call(
                "herdr.read",
                json!([pane, HERDR_SNAPSHOT_LINES]),
                CALL_DEADLINE,
            )
            .await
            .ok()
            .and_then(|m| m["text"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let (cols, rows) = size_for(&screen);
        if tx
            .send(Frame::Replay {
                data: terminal_lines(&screen),
                cols,
                rows,
            })
            .await
            .is_err()
        {
            return;
        }
        let mut renew = tokio::time::interval(HERDR_WATCH_RENEW);
        renew.tick().await;
        let mut last_sent: Option<Instant> = None;
        let mut newest: Option<String> = None;
        loop {
            let due = match (&newest, last_sent) {
                (Some(_), Some(at)) => at + HERDR_REPAINT_MIN_INTERVAL,
                (Some(_), None) => Instant::now(),
                (None, _) => Instant::now() + HERDR_WATCH_RENEW * 100,
            };
            tokio::select! {
                () = tx.closed() => return,
                _ = renew.tick() => self.watch(pane),
                () = tokio::time::sleep_until(due.into()), if newest.is_some() => {
                    let text = newest.take().unwrap_or_default();
                    last_sent = Some(Instant::now());
                    if tx.try_send(Frame::Output(format!("{REPAINT}{}", terminal_lines(&text)))).is_err() {
                        return;
                    }
                }
                event = events.recv() => match event {
                    Some(HerdrEvent::Screen(text)) => newest = Some(text),
                    Some(HerdrEvent::Gone) | None => {
                        let _ = tx.try_send(Frame::Exit(0));
                        return;
                    }
                },
            }
        }
    }
}

/// The pane ids a `herdrAgents` message lists.
fn panes(message: &Value) -> Vec<String> {
    message["agents"]
        .as_array()
        .map_or_else(Vec::new, |agents| {
            agents
                .iter()
                .filter_map(|a| a["paneId"].as_str().map(str::to_owned))
                .collect()
        })
}

/// The target a `shareCreate` names, or `None` unless it names exactly one well-formed one.
fn parse_target(msg: &Map<String, Value>) -> Option<Target> {
    let has = |key: &str| msg.contains_key(key);
    let text = |key: &str| {
        msg.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= MAX_REF_CHARS)
            .map(str::to_owned)
    };
    match msg.get("kind").and_then(Value::as_str)? {
        "cloud" if !has("sessionId") && !has("paneId") => {
            let id = msg.get("terminalId")?;
            // Number.isInteger: 5.0 is an integer, 5.5 is not.
            let id = id.as_i64().or_else(|| {
                id.as_f64()
                    .filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15)
                    .map(|f| {
                        #[allow(clippy::cast_possible_truncation)]
                        let whole = f as i64;
                        whole
                    })
            })?;
            Some(Target::Cloud(id))
        }
        "company" if !has("terminalId") && !has("paneId") => text("sessionId").map(Target::Company),
        "herdr" if !has("terminalId") && !has("sessionId") => text("paneId").map(Target::Herdr),
        _ => None,
    }
}

fn terminal_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// A size that fits a screen of text (`sizeFor`).
fn size_for(text: &str) -> (u16, u16) {
    let ansi =
        regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)").ok();
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let widest = lines
        .iter()
        .map(|line| {
            ansi.as_ref().map_or_else(
                || line.chars().count(),
                |re| re.replace_all(line, "").chars().count(),
            )
        })
        .max()
        .unwrap_or(0);
    let cols = widest.clamp(HERDR_COLS.0, HERDR_COLS.1);
    let rows = lines.len().clamp(HERDR_ROWS.0, HERDR_ROWS.1);
    (
        u16::try_from(cols).unwrap_or(u16::MAX),
        u16::try_from(rows).unwrap_or(u16::MAX),
    )
}

/// `escapeHtml`.
fn escape_html(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' | '<' | '>' | '"' | '\'' => format!("&#{};", u32::from(c)),
            other => other.to_string(),
        })
        .collect()
}

/// `viewerPage`: the page of a live link.
#[must_use]
pub fn viewer_page(label: &str) -> String {
    let title = escape_html(label);
    format!(
        "<!doctype html>\n<html lang=\"vi\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"robots\" content=\"noindex,nofollow\">\n<title>{title} · chỉ xem</title>\n<link rel=\"stylesheet\" href=\"/share-assets/viewer.css\">\n</head>\n<body>\n<header><strong>{title}</strong><span id=\"status\">Đang kết nối…</span><em>Chỉ xem</em></header>\n<main id=\"screen\"></main>\n<script src=\"/share-assets/viewer.js\"></script>\n</body>\n</html>"
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;

    use super::*;

    fn msg(value: &Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn a_target_names_exactly_one_well_formed_ref() {
        let parse = |v: Value| parse_target(&msg(&v));
        assert_eq!(
            parse(json!({ "kind": "cloud", "terminalId": 900_000_001 })),
            Some(Target::Cloud(900_000_001))
        );
        assert_eq!(
            parse(json!({ "kind": "cloud", "terminalId": 5.0 })),
            Some(Target::Cloud(5))
        );
        assert_eq!(parse(json!({ "kind": "cloud", "terminalId": 5.5 })), None);
        assert_eq!(
            parse(json!({ "kind": "cloud", "terminalId": 1, "paneId": "p" })),
            None
        );
        assert_eq!(parse(json!({ "kind": "herdr", "paneId": "" })), None);
        assert_eq!(
            parse(json!({ "kind": "herdr", "paneId": "w1:p2" })),
            Some(Target::Herdr("w1:p2".to_owned()))
        );
        assert_eq!(
            parse(json!({ "kind": "company", "sessionId": "x".repeat(201) })),
            None
        );
        assert_eq!(parse(json!({ "kind": "shell" })), None);
    }

    #[test]
    fn a_herdr_screen_gets_a_size_that_fits_it() {
        assert_eq!(size_for("a\nb"), (120, 24));
        assert_eq!(size_for(&"\x1b[31m".repeat(50)), (120, 24));
        assert_eq!(size_for(&"x".repeat(500)), (400, 24));
        assert_eq!(terminal_lines("a\nb\r\nc"), "a\r\nb\r\nc");
    }

    #[test]
    fn the_page_escapes_the_label() {
        let page = viewer_page("<b>&'\"");
        assert!(page.contains("<title>&#60;b&#62;&#38;&#39;&#34; · chỉ xem</title>"));
    }

    /// The store half: TTL clamp, newest first, expiry ends a link and its viewers.
    #[tokio::test]
    async fn links_expire_and_end_their_viewers() {
        let services = Arc::new(
            Services::start(
                "terminal",
                &pa_services::Settings::default(),
                pa_rpc::Registry::new(),
            )
            .await
            .expect("services"),
        );
        let clock = Arc::new(AtomicU64::new(1_000));
        let now = Arc::clone(&clock);
        let terminals = Terminals::new(Arc::clone(&services), true);
        let herdr: Mirror = Arc::new(Mutex::new((
            0,
            json!({ "snapshot": { "agents": [{ "paneId": "w1:p1" }] } }),
        )));
        let shares = Shares::with_clock(
            terminals,
            services,
            herdr,
            Box::new(move || now.load(Ordering::Relaxed)),
        );
        let create = |extra: Value| {
            let mut m = msg(
                &json!({ "type": "shareCreate", "requestId": "r", "kind": "herdr", "paneId": "w1:p1", "label": " L " }),
            );
            m.extend(msg(&extra));
            shares.handle(&m, true).expect("a share reply")
        };
        let first = create(json!({ "ttlMinutes": 0.001 }));
        assert_eq!(first["ok"], true, "{first}");
        assert_eq!(
            first["shares"][0]["expiresAt"], 61_000,
            "clamped to one minute"
        );
        assert_eq!(first["shares"][0]["label"], "L");
        clock.store(2_000, Ordering::Relaxed);
        let second = create(json!({}));
        assert_eq!(
            second["shares"][0]["token"], second["token"],
            "newest first"
        );
        let token = first["token"].as_str().expect("token").to_owned();
        assert_eq!(shares.label(&token).as_deref(), Some("L"));
        let viewer = shares.open(&token).await.expect("admitted");
        clock.store(61_000, Ordering::Relaxed);
        shares.sweep();
        assert!(viewer.ended.await.is_ok(), "the viewer hears the end");
        assert!(shares.label(&token).is_none());
        let refused = shares.handle(&msg(&json!({ "type": "shareCreate", "kind": "herdr", "paneId": "gone:p", "label": "x" })), true).expect("reply");
        assert_eq!(refused["reason"], REASON_NO_TERMINAL);
        assert_eq!(refused["requestId"], FALLBACK_REQUEST_ID);
        let read_only = shares
            .handle(&msg(&json!({ "type": "shareListRequest" })), false)
            .expect("reply");
        assert_eq!(read_only["shares"], json!([]));
        assert_eq!(read_only["reason"], REASON_READ_ONLY);
    }

    #[tokio::test]
    async fn a_link_seats_at_most_eight_viewers() {
        let services = Arc::new(
            Services::start(
                "terminal",
                &pa_services::Settings::default(),
                pa_rpc::Registry::new(),
            )
            .await
            .expect("services"),
        );
        let terminals = Terminals::new(Arc::clone(&services), true);
        let herdr: Mirror = Arc::new(Mutex::new((
            0,
            json!({ "snapshot": { "agents": [{ "paneId": "w1:p1" }] } }),
        )));
        let shares = Shares::with_clock(terminals, services, Arc::clone(&herdr), Box::new(|| 1));
        let made = shares
            .handle(&msg(&json!({ "type": "shareCreate", "kind": "herdr", "paneId": "w1:p1", "label": "x" })), true)
            .expect("reply");
        let token = made["token"].as_str().expect("token").to_owned();
        let mut seated = Vec::new();
        for _ in 0..MAX_VIEWERS {
            seated.push(shares.open(&token).await.expect("seat"));
        }
        assert_eq!(
            shares.open(&token).await.err(),
            Some((WS_CLOSE_SHARE_FULL, "too many viewers"))
        );
        seated.pop();
        assert!(
            shares.open(&token).await.is_ok(),
            "a seat frees when a viewer goes"
        );
        assert_eq!(
            shares.open("unknown-token-000000").await.err(),
            Some((WS_CLOSE_SHARE_UNKNOWN, "unknown link"))
        );
        // Full and the pane gone: Node checks the feed before the cap.
        *lock(&herdr) = (1, json!({ "snapshot": { "agents": [] } }));
        assert_eq!(
            shares.open(&token).await.err(),
            Some((WS_CLOSE_NO_SESSION, "no terminal"))
        );
    }
}
