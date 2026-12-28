//! What a feature is to the server. A feature lives in one file of this folder and never touches the
//! socket: it answers [`Request`]s and keeps [`Push`]ing to the topics clients have open.
//!
//! Life: built on its first request or topic; shut down with the server, and when its last client
//! leaves unless it is [`busy`](Feature::busy). Nothing may start in [`Spec::build`].

use std::pin::Pin;
use std::sync::Arc;

use pa_orchestra::screen::Screens;
use pa_orchestra::service::Service;
use pa_orchestra::wire::ServerMessage;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::mpsc;

use super::Config;

/// Longest answer or push. A list comes in pages instead.
pub const MAX_DATA_BYTES: usize = 256 * 1024;

pub(super) const UNKNOWN_COMMAND: &str = "Lệnh không hợp lệ";
const TOO_BIG: &str = "Nhiều dữ liệu quá, không gửi được";
const CLIENT_GONE: &str = "Trang đã đóng";

/// Work that is not done yet.
pub type Task<T> = Pin<Box<dyn Future<Output = T> + Send>>;
/// What a request brings (`Value::Null`: nothing but the yes), or why not, for the user.
pub type Answer = Result<Value, String>;

/// What every feature may use.
#[derive(Debug)]
pub struct Context {
    /// What the server was started from: the home, the page's folder, the programs.
    pub config: Config,
    /// The conductors.
    pub service: Arc<Service>,
}

/// Makes a feature without starting anything.
pub type Build = fn(&Arc<Context>) -> Arc<dyn Feature>;

/// A line of the registry.
pub struct Spec {
    /// The part of a request's name before the dot.
    pub name: &'static str,
    /// `None` while the feature is not built yet.
    pub build: Option<Build>,
}

/// A feature. Its requests of one client come one after the other, in order; those of different
/// clients, and topics, at the same time.
pub trait Feature: Send + Sync {
    /// Answers a request. It is finished even when its client leaves meanwhile.
    fn call(self: Arc<Self>, request: Request) -> Task<Answer>;

    /// Feeds a topic (`request.name`) until nobody follows it: then the task is dropped at its next
    /// `await`. The first push is the whole state. Ending by itself closes the topic, with the error
    /// as the reason shown.
    fn open(self: Arc<Self>, _request: Request, _push: Push) -> Task<Result<(), String>> {
        Box::pin(async { Err(UNKNOWN_COMMAND.to_owned()) })
    }

    /// Whether it must stay although no client is left, as an open terminal does.
    fn busy(&self) -> bool {
        false
    }

    /// Called once as the server starts, for work that goes on with no page open.
    fn resume(self: Arc<Self>) {}

    /// The terminals of the app, from the one feature that has them.
    fn screens(self: Arc<Self>) -> Option<Arc<dyn Screens>> {
        None
    }

    /// Ends everything it started.
    fn shutdown(self: Arc<Self>) -> Task<()> {
        Box::pin(async {})
    }
}

/// A request, or the opening of a topic.
#[derive(Debug)]
pub struct Request {
    /// The whole name, such as `usage.refresh`.
    pub name: String,
    /// See [`Request::params`].
    pub params: Value,
    /// The bytes `params.upload` named.
    pub upload: Option<Vec<u8>>,
}

impl Request {
    /// The params as the type of `pa_orchestra::contract`.
    ///
    /// # Errors
    /// They do not fit.
    pub fn params<T: DeserializeOwned>(&self) -> Result<T, String> {
        T::deserialize(&self.params).map_err(|_| UNKNOWN_COMMAND.to_owned())
    }
}

/// An answer or a push from its type.
///
/// # Errors
/// It is larger than a message may be.
pub fn data(data: impl Serialize) -> Answer {
    let data = serde_json::to_value(data).map_err(|error| error.to_string())?;
    // Counted as text, without keeping the text.
    let mut size = Size(0);
    let fits = serde_json::to_writer(&mut size, &data).is_ok();
    if fits {
        Ok(data)
    } else {
        Err(TOO_BIG.to_owned())
    }
}

/// Counts what is written to it and refuses more than a message may hold.
struct Size(usize);

impl std::io::Write for Size {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        if self.0 > MAX_DATA_BYTES {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Where a topic's data goes: to the one client that opened it.
#[derive(Debug, Clone)]
pub struct Push {
    pub(super) open: String,
    pub(super) out: mpsc::Sender<ServerMessage>,
}

impl Push {
    /// Waits while the client is slow, so nothing piles up.
    ///
    /// # Errors
    /// The data is too large, or the client is gone: end the topic with `?`.
    pub async fn send(&self, value: impl Serialize) -> Result<(), String> {
        let message = ServerMessage::Push {
            open: self.open.clone(),
            data: data(value)?,
        };
        let sent = self.out.send(message).await;
        sent.map_err(|_| CLIENT_GONE.to_owned())
    }
}
