//! The links that are open, and the one listener they share.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pa_orchestra::contract::share::{Share, ShareState};
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinHandle};

use crate::auth::timing_safe_eq;
use crate::discovery::random_uuid;

const MAX_LINKS: usize = 20;
const MAX_VIEWERS: u32 = 8;

const TOO_MANY: &str = "Đã đủ 20 link";
const CLOSING: &str = "Ứng dụng đang tắt";

pub(super) struct Links {
    state: Mutex<State>,
    /// Rings after every change.
    changed: watch::Sender<u64>,
}

impl Default for Links {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            changed: watch::Sender::new(0),
        }
    }
}

#[derive(Default)]
struct State {
    links: Vec<Link>,
    /// The listener, while there is a link.
    server: Option<Server>,
    closed: bool,
}

pub(super) struct Server {
    pub(super) port: u16,
    pub(super) task: JoinHandle<()>,
}

struct Link {
    conductor: String,
    token: String,
    ends_at: i64,
    viewers: u32,
    /// Dropped with the link: every viewer hears it.
    ended: watch::Sender<()>,
    expiry: AbortHandle,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.expiry.abort();
    }
}

/// What a viewer that got in holds.
pub(super) struct Seat {
    pub(super) conductor: String,
    pub(super) ended: watch::Receiver<()>,
    token: String,
}

/// Why a viewer did not get in: the close code to say it with.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refused {
    Unknown,
    Full,
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

fn same(token: &str, other: &str) -> bool {
    timing_safe_eq(token.as_bytes(), other.as_bytes())
}

impl Links {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ring(&self) {
        self.changed.send_modify(|count| *count += 1);
    }

    pub(super) fn changed(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    pub(super) fn any(&self) -> bool {
        !self.state().links.is_empty()
    }

    /// Adds a link in place of the conductor's old one. `listen` starts the listener when there is
    /// none; `expire` starts what ends this token at its time.
    pub(super) fn add(
        &self,
        conductor: &str,
        lasts: Duration,
        listen: impl FnOnce() -> Result<Server, String>,
        expire: impl FnOnce(String) -> AbortHandle,
    ) -> Result<(), String> {
        let token = random_uuid().map_err(|error| error.to_string())?;
        let mut state = self.state();
        if state.closed {
            return Err(CLOSING.to_owned());
        }
        state.links.retain(|link| link.conductor != conductor);
        if state.links.len() >= MAX_LINKS {
            return Err(TOO_MANY.to_owned());
        }
        if state.server.is_none() {
            state.server = Some(listen()?);
        }
        let lasts_ms = i64::try_from(lasts.as_millis()).unwrap_or(i64::MAX);
        state.links.push(Link {
            conductor: conductor.to_owned(),
            ends_at: now_ms().saturating_add(lasts_ms),
            viewers: 0,
            ended: watch::Sender::new(()),
            expiry: expire(token.clone()),
            token,
        });
        drop(state);
        self.ring();
        Ok(())
    }

    /// Drops the links `ends` picks; without any left, the listener stops.
    fn end_where(&self, ends: impl Fn(&Link) -> bool) {
        let mut state = self.state();
        state.links.retain(|link| !ends(link));
        if state.links.is_empty()
            && let Some(server) = state.server.take()
        {
            server.task.abort();
        }
        drop(state);
        self.ring();
    }

    /// Ends the conductor's link.
    pub(super) fn end(&self, conductor: &str) {
        self.end_where(|link| link.conductor == conductor);
    }

    pub(super) fn end_token(&self, token: &str) {
        self.end_where(|link| link.token == token);
    }

    /// Ends everything and frees the port; nothing opens any more.
    pub(super) async fn close(&self) {
        let server = {
            let mut state = self.state();
            state.closed = true;
            state.links.clear();
            state.server.take()
        };
        if let Some(server) = server {
            server.task.abort();
            let _ = server.task.await;
        }
        self.ring();
    }

    pub(super) fn state_of(&self, conductor: &str) -> Share {
        let state = self.state();
        let link = state.links.iter().find(|link| link.conductor == conductor);
        let Some((link, server)) = link.zip(state.server.as_ref()) else {
            return Share {
                state: ShareState::Off,
                url: None,
                ends_at: None,
                viewers: 0,
            };
        };
        Share {
            state: ShareState::On,
            url: Some(format!(
                "http://127.0.0.1:{}/?token={}",
                server.port, link.token
            )),
            ends_at: Some(link.ends_at),
            viewers: link.viewers,
        }
    }

    /// Lets a viewer in with `token`.
    pub(super) fn enter(&self, token: &str) -> Result<Seat, Refused> {
        let mut state = self.state();
        let link = state.links.iter_mut().find(|l| same(&l.token, token));
        // Its time is also checked here: a computer that slept wakes its timers late.
        let link = link
            .filter(|link| link.ends_at > now_ms())
            .ok_or(Refused::Unknown)?;
        if link.viewers >= MAX_VIEWERS {
            return Err(Refused::Full);
        }
        link.viewers += 1;
        let seat = Seat {
            conductor: link.conductor.clone(),
            ended: link.ended.subscribe(),
            token: link.token.clone(),
        };
        drop(state);
        self.ring();
        Ok(seat)
    }

    /// Whether the time of the seat's link has passed; the link then ends.
    pub(super) fn overdue(&self, seat: &Seat) -> bool {
        let state = self.state();
        let link = state.links.iter().find(|l| l.token == seat.token);
        let overdue = link.is_some_and(|link| link.ends_at <= now_ms());
        drop(state);
        if overdue {
            self.end_token(&seat.token);
        }
        overdue
    }

    pub(super) fn leave(&self, seat: &Seat) {
        let mut state = self.state();
        if let Some(link) = state.links.iter_mut().find(|l| l.token == seat.token) {
            link.viewers = link.viewers.saturating_sub(1);
        }
        drop(state);
        self.ring();
    }
}
