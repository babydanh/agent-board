//! One client's use of the features: its requests in order per feature (the slow ones on their
//! own), the topics it has open, and the bytes it is sending.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::task::Poll;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pa_orchestra::contract;
use pa_orchestra::wire::ServerMessage;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};

use super::asked;
use super::feature::{Answer, Feature, Push, Request, Task, UNKNOWN_COMMAND};
use super::registry::Registry;

/// Messages of features that wait for a client that reads slowly.
const MAX_WAITING: usize = 16;
/// Requests of one client that wait for one feature.
const MAX_QUEUED: usize = 64;
const MAX_TOPICS: usize = 32;
/// Unused uploads of one client; the oldest make place.
const MAX_UPLOAD_BYTES: usize = 16 * 1024 * 1024;

/// Nothing may wait behind these: a folder is looked for, a machine is woken for its shell.
const SLOW: [&str; 2] = ["desktop.pickFolder", "terminal.start"];

const BUSY: &str = "Đang bận, thử lại sau";
const TOO_MANY_TOPICS: &str = "Đang mở quá nhiều thứ";
const TOO_LARGE: &str = "Tệp quá lớn";
const NO_UPLOAD: &str = "Chưa nhận được tệp";
const BROKE: &str = "Phần này vừa gặp lỗi, thử lại nhé";

pub(super) struct Client {
    number: u64,
    registry: Arc<Registry>,
    out: mpsc::Sender<ServerMessage>,
    inbox: mpsc::Receiver<ServerMessage>,
    /// By feature, and [`FOLDER_DIALOG`].
    queues: HashMap<&'static str, mpsc::Sender<(String, Request)>>,
    workers: JoinSet<()>,
    topics: HashMap<String, AbortHandle>,
    feeds: JoinSet<()>,
    uploads: VecDeque<(String, Vec<u8>)>,
    stop: watch::Receiver<bool>,
}

fn refused(command_id: String, message: String) -> ServerMessage {
    ServerMessage::Refused {
        command_id,
        message,
    }
}

fn answered(command_id: String, answer: Answer) -> ServerMessage {
    match answer {
        Ok(Value::Null) => ServerMessage::Ack { command_id },
        Ok(data) => ServerMessage::Reply { command_id, data },
        Err(message) => refused(command_id, message),
    }
}

impl Client {
    pub(super) fn new(registry: Arc<Registry>, stop: watch::Receiver<bool>) -> Self {
        let (out, inbox) = mpsc::channel(MAX_WAITING);
        Self {
            number: registry.number(),
            registry,
            out,
            inbox,
            queues: HashMap::new(),
            workers: JoinSet::new(),
            topics: HashMap::new(),
            feeds: JoinSet::new(),
            uploads: VecDeque::new(),
            stop,
        }
    }

    /// Whether a frame is for the features, not for the conductors.
    pub(super) fn takes(frame: &Value) -> bool {
        let kind = frame["type"].as_str().unwrap_or_default();
        matches!(kind, "open" | "close" | "upload") || kind.contains('.')
    }

    /// The next message of a feature. Waits for good when there is none.
    pub(super) async fn next(&mut self) -> ServerMessage {
        match self.inbox.recv().await {
            Some(message) => message,
            // Never: this client holds a sender itself.
            None => std::future::pending().await,
        }
    }

    /// Takes a frame; the answer, unless it comes later through [`Client::next`].
    pub(super) fn handle(&mut self, command_id: String, frame: Value) -> Option<ServerMessage> {
        let done = match frame["type"].as_str() {
            Some("open") => self.open(frame),
            Some("close") => self.close(frame),
            Some("upload") => self.upload(frame),
            _ => match self.request(frame) {
                Ok(()) => return None,
                Err(message) => Err(message),
            },
        };
        Some(answered(command_id, done.map(|()| Value::Null)))
    }

    fn request(&mut self, frame: Value) -> Result<(), String> {
        let request: contract::Request = read(frame)?;
        let (name, feature) = self.registry.feature(&request.name, self.number)?;
        let upload = self.take_upload(&request.params)?;
        let slow = SLOW.into_iter().find(|slow| *slow == request.name);
        let line = slow.unwrap_or(name);
        let queue = self.queues.entry(line).or_insert_with(|| {
            let (queue, requests) = mpsc::channel(MAX_QUEUED);
            self.workers
                .spawn(work(feature, requests, self.out.clone()));
            queue
        });
        let work = Request {
            name: request.name,
            params: request.params,
            upload,
        };
        let queued = queue.try_send((request.command_id, work));
        queued.map_err(|_| BUSY.to_owned())
    }

    fn open(&mut self, frame: Value) -> Result<(), String> {
        let open: contract::Open = read(frame)?;
        self.topics.retain(|_, feed| !feed.is_finished());
        while self.feeds.try_join_next().is_some() {}
        if self.topics.len() >= MAX_TOPICS {
            return Err(TOO_MANY_TOPICS.to_owned());
        }
        let (_, feature) = self.registry.feature(&open.topic, self.number)?;
        let request = Request {
            name: open.topic,
            params: open.params,
            upload: None,
        };
        let push = Push {
            open: open.command_id.clone(),
            out: self.out.clone(),
        };
        let feed = self.feeds.spawn(feed(feature, request, push));
        if let Some(old) = self.topics.insert(open.command_id, feed) {
            old.abort();
        }
        Ok(())
    }

    fn close(&mut self, frame: Value) -> Result<(), String> {
        let close: contract::Close = read(frame)?;
        // One that ended by itself is as good as closed.
        if let Some(feed) = self.topics.remove(&close.open) {
            feed.abort();
        }
        Ok(())
    }

    fn upload(&mut self, frame: Value) -> Result<(), String> {
        let upload: contract::Upload = read(frame)?;
        let part = STANDARD.decode(upload.data);
        let part = part.map_err(|_| UNKNOWN_COMMAND.to_owned())?;
        let at = self
            .uploads
            .iter()
            .position(|(id, _)| *id == upload.upload_id);
        let (id, mut bytes) = at
            .and_then(|at| self.uploads.remove(at))
            .unwrap_or((upload.upload_id, Vec::new()));
        if bytes.len() + part.len() > MAX_UPLOAD_BYTES {
            return Err(TOO_LARGE.to_owned());
        }
        bytes.extend(part);
        self.uploads.push_back((id, bytes));
        while self.uploads.iter().map(|(_, b)| b.len()).sum::<usize>() > MAX_UPLOAD_BYTES {
            self.uploads.pop_front();
        }
        Ok(())
    }

    fn take_upload(&mut self, params: &Value) -> Result<Option<Vec<u8>>, String> {
        let Some(wanted) = params["upload"].as_str() else {
            return Ok(None);
        };
        let at = self.uploads.iter().position(|(id, _)| id == wanted);
        let upload = at.and_then(|at| self.uploads.remove(at)).ok_or(NO_UPLOAD)?;
        Ok(Some(upload.1))
    }

    /// The client is gone: its topics end now, its requests are finished first.
    pub(super) fn leave(self) {
        let Self {
            number,
            registry,
            queues,
            mut workers,
            stop,
            ..
        } = self;
        drop(queues);
        tokio::spawn(async move {
            let rest = async { while workers.join_next().await.is_some() {} };
            tokio::select! {
                () = rest => {}
                () = asked(stop) => {}
            }
            registry.leave(number).await;
        });
    }
}

fn read<T: serde::de::DeserializeOwned>(frame: Value) -> Result<T, String> {
    serde_json::from_value(frame).map_err(|_| UNKNOWN_COMMAND.to_owned())
}

/// One queue of a client's requests to a feature, in order.
async fn work(
    feature: Arc<dyn Feature>,
    mut requests: mpsc::Receiver<(String, Request)>,
    out: mpsc::Sender<ServerMessage>,
) {
    while let Some((command_id, request)) = requests.recv().await {
        let answer = caught(Arc::clone(&feature).call(request)).await;
        // A client that left does not hear it; the work is done all the same.
        let _ = out.send(answered(command_id, answer)).await;
    }
}

/// A feature's work, with a panic in it turned into an error: the client still gets its answer
/// and the next request is served.
async fn caught<T>(mut task: Task<Result<T, String>>) -> Result<T, String> {
    std::future::poll_fn(move |cx| {
        let polled = catch_unwind(AssertUnwindSafe(|| task.as_mut().poll(cx)));
        polled.unwrap_or_else(|_| Poll::Ready(Err(BROKE.to_owned())))
    })
    .await
}

async fn feed(feature: Arc<dyn Feature>, request: Request, push: Push) {
    let Push { open, out } = push.clone();
    let message = caught(feature.open(request, push)).await.err();
    let _ = out.send(ServerMessage::Closed { open, message }).await;
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
