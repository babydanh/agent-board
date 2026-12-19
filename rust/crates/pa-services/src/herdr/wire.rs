//! herdr's socket protocol: one NDJSON request per short-lived connection,
//! and long-lived `events.subscribe` streams (`call`/`openEventStream` of
//! `herdrLink.ts`).

use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::AbortHandle;

use super::error::{Code, HerdrError, REPLY_TOO_LARGE_MESSAGE, request_error};
use super::node_path::Style;

/// Longest reply line accepted.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const READ_CHUNK: usize = 64 * 1024;
const SUBSCRIBE_REQUEST_ID: &str = "subscribe";

/// Resolves the herdr socket as herdr's own CLI does: `HERDR_SOCKET_PATH`, then
/// `HERDR_SESSION` under the config directory, then the default socket.
pub(crate) fn resolve_socket_path(
    env: &dyn Fn(&str) -> Option<String>,
    style: Style,
    home: &str,
) -> String {
    use super::node_path::join;
    if let Some(explicit) = env("HERDR_SOCKET_PATH").filter(|value| !value.is_empty()) {
        return explicit;
    }
    let config_dir = match style {
        Style::Windows => {
            let roaming =
                env("APPDATA").unwrap_or_else(|| join(style, &[home, "AppData", "Roaming"]));
            join(style, &[&roaming, "herdr"])
        }
        Style::Posix => join(style, &[home, ".config", "herdr"]),
    };
    match env("HERDR_SESSION").filter(|value| !value.is_empty()) {
        Some(session) => join(style, &[&config_dir, "sessions", &session, "herdr.sock"]),
        None => join(style, &[&config_dir, "herdr.sock"]),
    }
}

/// Windows herdr listens on a named pipe whose name is the socket path.
pub(crate) fn endpoint(socket_path: &str, style: Style) -> String {
    let prefix = pa_os::pipe::WINDOWS_PIPE_PREFIX;
    if style == Style::Posix || socket_path.starts_with(prefix) {
        socket_path.to_owned()
    } else {
        format!("{prefix}{socket_path}")
    }
}

/// Splits a byte stream into non-empty UTF-8 lines; refuses a line over 16 MiB.
#[derive(Default)]
struct LineReader {
    pending: Vec<u8>,
}

impl LineReader {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, HerdrError> {
        self.pending.extend_from_slice(chunk);
        let mut lines = Vec::new();
        while let Some(newline) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=newline).collect();
            let text = String::from_utf8_lossy(&line[..newline]).into_owned();
            if !text.is_empty() {
                lines.push(text);
            }
        }
        if self.pending.len() > MAX_LINE_BYTES {
            return Err(HerdrError::new(Code::Rejected, REPLY_TOO_LARGE_MESSAGE));
        }
        Ok(lines)
    }
}

/// One wire line: a JSON object, else the reply is invalid.
fn parse_line(line: &str) -> Result<Map<String, Value>, HerdrError> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Object(envelope)) => Ok(envelope),
        _ => Err(HerdrError::invalid_reply()),
    }
}

/// The error an `error` member stands for: its string `code`, else none.
fn envelope_error(error: &Value) -> (String, HerdrError) {
    let code = error
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or_default();
    (code.to_owned(), request_error(code))
}

/// Sends one request on its own connection and waits for the reply with its `id`.
/// The caller bounds the wait; dropping the future closes the connection.
pub(crate) async fn request(
    endpoint: &str,
    id: &str,
    method: &str,
    params: &Value,
) -> Result<Value, HerdrError> {
    let mut stream = pa_os::pipe::connect(endpoint)
        .await
        .map_err(|_| HerdrError::unreachable())?;
    let line = format!(
        "{}\n",
        json!({ "id": id, "method": method, "params": params })
    );
    stream
        .write_all(line.as_bytes())
        .await
        .map_err(|_| HerdrError::unreachable())?;
    let mut reader = LineReader::default();
    let mut buffer = vec![0_u8; READ_CHUNK];
    loop {
        let read = stream
            .read(&mut buffer)
            .await
            .map_err(|_| HerdrError::unreachable())?;
        if read == 0 {
            return Err(HerdrError::closed());
        }
        for line in reader.push(&buffer[..read])? {
            let mut reply = parse_line(&line)?;
            if reply.get("id").and_then(Value::as_str) != Some(id) {
                continue;
            }
            if let Some(error) = reply.get("error") {
                return Err(envelope_error(error).1);
            }
            return Ok(reply.remove("result").unwrap_or(Value::Null));
        }
    }
}

/// What a subscription stream reports, in wire order.
pub(crate) trait StreamHandler: Send + Sync + 'static {
    /// herdr acknowledged the subscription (`subscription_started`).
    fn started(&self);
    /// A pushed `{event, data}` line.
    fn event(&self, event: &str, data: &Value);
    /// The stream ended; `code` is herdr's error code when herdr sent one.
    fn failed(&self, code: Option<&str>, error: HerdrError);
}

/// Opens an `events.subscribe` stream; aborting the handle closes it without a `failed`
/// once the handler is past its current line.
pub(crate) fn subscribe(
    endpoint: String,
    subscriptions: Value,
    handler: impl StreamHandler,
) -> AbortHandle {
    tokio::spawn(async move {
        let (code, error) = run_stream(&endpoint, &subscriptions, &handler).await;
        handler.failed(code.as_deref(), error);
    })
    .abort_handle()
}

async fn run_stream(
    endpoint: &str,
    subscriptions: &Value,
    handler: &impl StreamHandler,
) -> (Option<String>, HerdrError) {
    let Ok(mut stream) = pa_os::pipe::connect(endpoint).await else {
        return (None, HerdrError::unreachable());
    };
    let line = format!(
        "{}\n",
        json!({ "id": SUBSCRIBE_REQUEST_ID, "method": "events.subscribe", "params": { "subscriptions": subscriptions } })
    );
    if stream.write_all(line.as_bytes()).await.is_err() {
        return (None, HerdrError::unreachable());
    }
    let mut reader = LineReader::default();
    let mut buffer = vec![0_u8; READ_CHUNK];
    loop {
        let read = match stream.read(&mut buffer).await {
            Ok(0) => return (None, HerdrError::closed()),
            Ok(read) => read,
            Err(_) => return (None, HerdrError::unreachable()),
        };
        let lines = match reader.push(&buffer[..read]) {
            Ok(lines) => lines,
            Err(error) => return (None, error),
        };
        for line in lines {
            let message = match parse_line(&line) {
                Ok(message) => message,
                Err(error) => return (None, error),
            };
            if let Some(error) = message.get("error") {
                let (code, error) = envelope_error(error);
                return (Some(code), error);
            }
            if let Some(event) = message.get("event").and_then(Value::as_str) {
                handler.event(event, message.get("data").unwrap_or(&Value::Null));
                continue;
            }
            let started = message
                .get("result")
                .and_then(|result| result.get("type"))
                .and_then(Value::as_str)
                == Some("subscription_started");
            if started {
                handler.started();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn herdr_socket_path_should_win_over_session_and_default() {
        let lookup = env(&[
            ("HERDR_SOCKET_PATH", "C:\\custom\\herdr.sock"),
            ("HERDR_SESSION", "dev"),
        ]);
        assert_eq!(
            resolve_socket_path(&lookup, Style::Windows, "C:\\Users\\me"),
            "C:\\custom\\herdr.sock"
        );
    }

    #[test]
    fn a_named_session_should_sit_under_the_config_directory() {
        let lookup = env(&[("HERDR_SESSION", "dev"), ("APPDATA", "C:\\Roaming")]);
        assert_eq!(
            resolve_socket_path(&lookup, Style::Windows, "C:\\Users\\me"),
            "C:\\Roaming\\herdr\\sessions\\dev\\herdr.sock"
        );
    }

    #[test]
    fn the_default_should_be_under_appdata_on_windows_and_dot_config_elsewhere() {
        assert_eq!(
            resolve_socket_path(&env(&[("APPDATA", "C:\\Roaming")]), Style::Windows, "C:\\x"),
            "C:\\Roaming\\herdr\\herdr.sock"
        );
        assert_eq!(
            resolve_socket_path(&env(&[]), Style::Posix, "/home/me"),
            "/home/me/.config/herdr/herdr.sock"
        );
    }

    #[test]
    fn windows_socket_paths_should_become_pipes_exactly_once() {
        assert_eq!(
            endpoint("C:\\Users\\me\\herdr.sock", Style::Windows),
            "\\\\.\\pipe\\C:\\Users\\me\\herdr.sock"
        );
        assert_eq!(
            endpoint("\\\\.\\pipe\\already", Style::Windows),
            "\\\\.\\pipe\\already"
        );
        assert_eq!(endpoint("/tmp/herdr.sock", Style::Posix), "/tmp/herdr.sock");
    }

    #[test]
    fn the_line_reader_should_skip_empty_lines_and_keep_a_partial_one() {
        let mut reader = LineReader::default();
        assert_eq!(reader.push(b"a\n\nb").unwrap(), vec!["a".to_owned()]);
        assert_eq!(reader.push(b"c\n").unwrap(), vec!["bc".to_owned()]);
    }

    #[test]
    fn a_reply_that_is_not_an_object_should_be_invalid() {
        assert!(parse_line("[1]").is_err());
    }
}
