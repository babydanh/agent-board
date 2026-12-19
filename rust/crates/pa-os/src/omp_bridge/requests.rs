//! The owner's side: prompts, abort, questions and reads, each correlated with the extension's
//! answer and bounded by its own deadline (a timer task, as Node's setTimeout, so a caller that
//! stops waiting never leaves a slot held).

use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::oneshot;

use super::json::Obj;
use super::parse::{model_catalog, non_empty, question_answers, same_number, session_description};
use super::prompt::{PromptPayload, payload, validate_images};
use super::{
    ABORT_TIMEOUT, BridgeError, CATALOG_TIMEOUT, INFO_TIMEOUT, Inner, MAX_PENDING_INFO_REQUESTS,
    MAX_PENDING_MODEL_REQUESTS, MAX_PENDING_PROMPTS, PROMPT_ACK_TIMEOUT, PROTOCOL_VERSION, State,
    answer_error, lock, same_run, text_of,
};

/// One outstanding answer.
pub(super) struct Waiter {
    token: u64,
    tx: oneshot::Sender<Result<String, BridgeError>>,
    timer: tokio::task::AbortHandle,
}

impl Waiter {
    pub(super) fn settle(self, result: Result<String, BridgeError>) {
        self.timer.abort();
        let _ = self.tx.send(result);
    }
}

/// Which correlated answers a slot holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    /// `models_request` / `models_result`.
    Catalog,
    /// `info_request` / `info_result`.
    Info,
    /// `prompt` / `prompt_result`.
    Prompt,
}

impl Read {
    fn map(self, state: &mut State) -> &mut HashMap<String, Waiter> {
        match self {
            Self::Catalog => &mut state.catalogs,
            Self::Info => &mut state.infos,
            Self::Prompt => &mut state.prompts,
        }
    }

    fn timeout(self) -> (Duration, BridgeError) {
        match self {
            Self::Catalog => (
                CATALOG_TIMEOUT,
                error("omp_model_catalog_timeout", "catalog_timeout"),
            ),
            Self::Info => (
                INFO_TIMEOUT,
                error("omp_session_info_timeout", "info_timeout"),
            ),
            Self::Prompt => (
                PROMPT_ACK_TIMEOUT,
                error("omp_bridge_prompt_ack_timeout", "prompt_ack_timeout"),
            ),
        }
    }
}

fn error(code: &str, key: &str) -> BridgeError {
    BridgeError::new(code, text_of(key))
}

fn identity_frame(kind: &str, id: Option<&str>, inner: &Inner) -> Obj {
    let obj = Obj::new().num("v", PROTOCOL_VERSION).str("t", kind);
    let obj = match id {
        Some(id) => obj.str("id", id),
        None => obj,
    };
    obj.str("sessionId", &inner.config.session_id)
        .num("runEpoch", inner.config.run_epoch)
}

impl Inner {
    /// Registers an answer slot with its deadline; the receiver settles exactly once.
    fn hold(
        self: &Arc<Self>,
        state: &mut State,
        read: Read,
        id: &str,
    ) -> oneshot::Receiver<Result<String, BridgeError>> {
        let (tx, rx) = oneshot::channel();
        let token = state.token();
        let (deadline, timeout) = read.timeout();
        let weak = Arc::downgrade(self);
        let key = id.to_owned();
        let timer = tokio::spawn(async move {
            tokio::time::sleep(deadline).await;
            if let Some(inner) = weak.upgrade() {
                inner.settle(read, &key, Some(token), Err(timeout));
            }
        });
        let waiter = Waiter {
            token,
            tx,
            timer: timer.abort_handle(),
        };
        read.map(state).insert(id.to_owned(), waiter);
        rx
    }

    fn settle(
        &self,
        read: Read,
        id: &str,
        token: Option<u64>,
        result: Result<String, BridgeError>,
    ) {
        let mut state = lock(&self.state);
        let map = read.map(&mut state);
        if token.is_some_and(|token| map.get(id).map(|w| w.token) != Some(token)) {
            return;
        }
        if let Some(waiter) = map.remove(id) {
            waiter.settle(result);
        }
    }

    pub(super) async fn send_prompt(self: &Arc<Self>, input: &str) -> Result<(), BridgeError> {
        let line = super::parse::Line::parse(input);
        let empty = Map::new();
        let fields = line
            .as_ref()
            .map_or_else(HashMap::new, super::parse::Line::fields);
        let input = line
            .as_ref()
            .and_then(|line| line.value.as_object())
            .unwrap_or(&empty);
        let Some(id) = non_empty(input.get("requestId")) else {
            return Err(BridgeError::new(
                "omp_bridge_bad_request_id",
                "a prompt needs a request id",
            ));
        };
        // A restart mints a new epoch, so a prompt composed for the previous run must not land
        // in the session that replaced it.
        let epoch = input.get("runEpoch");
        if epoch.is_some() && !same_number(epoch, self.config.run_epoch) {
            return Err(BridgeError::of("stale_run_identity"));
        }
        let Some(text) = input.get("text").and_then(Value::as_str) else {
            return Err(BridgeError::of("prompt_not_text"));
        };
        let image_count = validate_images(input.get("images"))?;
        let deliver_as = match input.get("delivery").and_then(Value::as_str) {
            Some("steer") => Some("steer"),
            Some("follow_up") => Some("followUp"),
            _ => None,
        };
        let frames = payload(&PromptPayload {
            id,
            text,
            deliver_as,
            images: fields.get("images").copied(),
            image_count,
        });
        let (acked, written) = {
            let mut state = lock(&self.state);
            if state.prompts.len() >= MAX_PENDING_PROMPTS {
                return Err(BridgeError::of("too_many_pending"));
            }
            if state.prompts.contains_key(id) {
                return Err(BridgeError::of("duplicate_request_id"));
            }
            state.live()?;
            let acked = self.hold(&mut state, Read::Prompt, id);
            (acked, state.write_acked(frames))
        };
        if !written.await.unwrap_or(false) {
            self.settle(Read::Prompt, id, None, Err(BridgeError::disconnected()));
            return Err(BridgeError::disconnected());
        }
        acked
            .await
            .unwrap_or_else(|_| Err(BridgeError::disconnected()))
            .map(drop)
    }

    pub(super) async fn abort(self: &Arc<Self>) -> Result<(), BridgeError> {
        let (rx, written, id, token) = {
            let mut state = lock(&self.state);
            state.live()?;
            if state.abort.is_some() {
                return Err(BridgeError::of("abort_pending"));
            }
            state.abort_counter += 1;
            let id = format!("abort-{}", state.abort_counter);
            let (tx, rx) = oneshot::channel();
            let token = state.token();
            let weak = Arc::downgrade(self);
            let timer = tokio::spawn(abort_timer(weak, token));
            state.abort = Some((
                id.clone(),
                Waiter {
                    token,
                    tx,
                    timer: timer.abort_handle(),
                },
            ));
            let frame = identity_frame("abort", Some(&id), self).frame();
            (rx, state.write_acked(frame), id, token)
        };
        if !written.await.unwrap_or(false) {
            self.settle_abort(&id, Some(token), Err(BridgeError::disconnected()));
        }
        rx.await
            .unwrap_or_else(|_| Err(BridgeError::disconnected()))
            .map(drop)
    }

    fn settle_abort(&self, id: &str, token: Option<u64>, result: Result<String, BridgeError>) {
        let mut state = lock(&self.state);
        let held = state
            .abort
            .as_ref()
            .map(|(held, waiter)| (held.as_str(), waiter.token));
        let matches = held.is_some_and(|(held, held_token)| {
            held == id && token.is_none_or(|token| token == held_token)
        });
        if matches && let Some((_, waiter)) = state.abort.take() {
            waiter.settle(result);
        }
    }

    pub(super) async fn question(&self, input: &str, kind: &str) -> Result<(), BridgeError> {
        let line = super::parse::Line::parse(input);
        let empty = Map::new();
        let input = line
            .as_ref()
            .and_then(|line| line.value.as_object())
            .unwrap_or(&empty);
        let malformed = || BridgeError::of("question_malformed");
        let question_id = non_empty(input.get("questionId")).ok_or_else(malformed)?;
        let epoch = input.get("runEpoch");
        if epoch.is_some() && !same_number(epoch, self.config.run_epoch) {
            return Err(BridgeError::of("stale_run_identity"));
        }
        lock(&self.state).live()?;
        let frame = identity_frame(kind, None, self).str("questionId", question_id);
        let frame = if kind == "question_result" {
            let answers = question_answers(input.get("answers")).ok_or_else(malformed)?;
            frame.raw("answers", &answers)
        } else {
            frame.str("code", non_empty(input.get("code")).ok_or_else(malformed)?)
        };
        let written = {
            let state = lock(&self.state);
            state.live()?;
            state.write_acked(frame.frame())
        };
        if written.await.unwrap_or(false) {
            Ok(())
        } else {
            Err(BridgeError::disconnected())
        }
    }

    pub(super) async fn read(self: &Arc<Self>, read: Read) -> Result<String, BridgeError> {
        let (limit, busy, kind, prefix) = match read {
            Read::Catalog => (
                MAX_PENDING_MODEL_REQUESTS,
                error("omp_model_catalog_busy", "catalog_busy"),
                "models_request",
                "catalog",
            ),
            _ => (
                MAX_PENDING_INFO_REQUESTS,
                error("omp_session_info_busy", "info_busy"),
                "info_request",
                "info",
            ),
        };
        let rx = {
            let mut state = lock(&self.state);
            // The bound is checked before the write so an over-subscribed caller learns
            // immediately instead of joining a queue that will not be drained.
            if read.map(&mut state).len() >= limit {
                return Err(busy);
            }
            state.live()?;
            let counter = match read {
                Read::Catalog => &mut state.catalog_counter,
                _ => &mut state.info_counter,
            };
            *counter += 1;
            let id = format!("{prefix}-{counter}");
            let rx = self.hold(&mut state, read, &id);
            state.write(identity_frame(kind, Some(&id), self).frame(), None);
            rx
        };
        rx.await
            .unwrap_or_else(|_| Err(BridgeError::disconnected()))
    }

    pub(super) async fn receive_abort_result(&self, frame: &Map<String, Value>) {
        let id = frame
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let held = lock(&self.state)
            .abort
            .as_ref()
            .is_some_and(|(held, _)| *held == id);
        if !held {
            return;
        }
        if !same_run(frame, &self.config) {
            self.report_key("stale_run_identity").await;
            return;
        }
        let result = if frame.get("ok") == Some(&Value::Bool(true)) {
            Ok(String::new())
        } else {
            Err(BridgeError::of("abort_failed"))
        };
        self.settle_abort(&id, None, result);
    }

    pub(super) async fn receive_prompt_result(&self, frame: &Map<String, Value>) {
        let Some(id) = self.held_id(Read::Prompt, frame) else {
            return;
        };
        if !self.same_run_or_settle(Read::Prompt, &id, frame).await {
            return;
        }
        let result = if frame.get("ok") == Some(&Value::Bool(true)) {
            Ok(String::new())
        } else {
            Err(answer_error(
                frame,
                "omp_bridge_prompt_delivery_failed",
                "prompt_delivery_failed",
            ))
        };
        self.settle(Read::Prompt, &id, None, result);
    }

    pub(super) async fn receive_read_result(&self, read: Read, frame: &Map<String, Value>) {
        let Some(id) = self.held_id(read, frame) else {
            return;
        };
        if !self.same_run_or_settle(read, &id, frame).await {
            return;
        }
        let (unavailable, malformed) = match read {
            Read::Catalog => (
                ("omp_model_catalog_unavailable", "catalog_unavailable"),
                ("omp_model_catalog_malformed", "catalog_malformed"),
            ),
            _ => (
                ("omp_session_info_unavailable", "info_unavailable"),
                ("omp_session_info_malformed", "info_malformed"),
            ),
        };
        if frame.get("ok") != Some(&Value::Bool(true)) {
            self.settle(
                read,
                &id,
                None,
                Err(answer_error(frame, unavailable.0, unavailable.1)),
            );
            return;
        }
        let parsed = match read {
            Read::Catalog => model_catalog(frame.get("catalog")).map(|models| {
                Obj::new()
                    .str("sessionId", &self.config.session_id)
                    .num("runEpoch", self.config.run_epoch)
                    .raw("models", &models)
                    .end()
            }),
            _ => session_description(frame.get("info")),
        };
        if let Some(answer) = parsed {
            self.settle(read, &id, None, Ok(answer));
            return;
        }
        self.report("omp_bridge_malformed_frame", text_of(malformed.1))
            .await;
        self.settle(read, &id, None, Err(error(malformed.0, malformed.1)));
    }

    fn held_id(&self, read: Read, frame: &Map<String, Value>) -> Option<String> {
        let id = non_empty(frame.get("id"))?;
        read.map(&mut lock(&self.state))
            .contains_key(id)
            .then(|| id.to_owned())
    }

    /// Identity is checked before the payload: an answer stamped for another run is not this
    /// run's answer, whatever it contains.
    async fn same_run_or_settle(&self, read: Read, id: &str, frame: &Map<String, Value>) -> bool {
        if same_run(frame, &self.config) {
            return true;
        }
        self.report_key("stale_run_identity").await;
        self.settle(read, id, None, Err(BridgeError::of("stale_run_identity")));
        false
    }
}

async fn abort_timer(inner: Weak<Inner>, token: u64) {
    tokio::time::sleep(ABORT_TIMEOUT).await;
    if let Some(inner) = inner.upgrade() {
        let id = lock(&inner.state).abort.as_ref().map(|(id, _)| id.clone());
        if let Some(id) = id {
            inner.settle_abort(&id, Some(token), Err(BridgeError::of("abort_timeout")));
        }
    }
}
