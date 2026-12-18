//! Is a board already running? Reads `~/.pixel-agents/server.json` (written
//! by the Node board) and asks `GET /api/health` on its port and on ours.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::owner::{self, Owner};

/// The fields of `server.json` this app needs. `Debug` hides the token.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerRecord {
    pub port: u16,
    pub pid: u32,
    token: String,
    /// `false` for an embedded VS Code server (no board UI).
    pub serves_spa: bool,
}

/// A board that answers `/api/health`. `Debug` hides the token.
#[derive(Clone, PartialEq, Eq)]
pub struct RunningBoard {
    pub port: u16,
    /// The pid the board reported itself (the process to stop).
    pub pid: u32,
    /// Only when `server.json` names this very process.
    token: Option<String>,
}

/// Outcome of the check before starting a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// No board answers: start our own.
    Free,
    /// A board answers: attach to it or stop it.
    Running(RunningBoard),
}

/// `~/.pixel-agents/server.json`, the pointer the Node board writes.
const SERVER_JSON: [&str; 2] = [".pixel-agents", "server.json"];
/// A loopback board answers at once; anything slower is not one.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
/// The whole exchange, so a peer that dribbles bytes cannot stall the app.
const HEALTH_DEADLINE: Duration = Duration::from_secs(3);
/// A health reply is a few dozen bytes.
const MAX_REPLY: usize = 64 * 1024;

/// Decides between starting a server and offering the board that answers.
///
/// `health` returns the pid a board on that port reports; `owner` asks the
/// OS which process owns the LISTEN socket there. The `server.json` port is
/// asked first (an embedded VS Code server is not a board), then ours. The
/// token is kept only when the socket owner, the `server.json` pid and the
/// reported pid are one process of the current user, so neither a stale
/// record nor a process that lies about its pid gets the token.
pub fn decide(
    record: Option<&ServerRecord>,
    own_port: u16,
    health: impl Fn(u16) -> Option<u32>,
    owner: impl Fn(u16) -> Option<Owner>,
) -> Probe {
    let board = record.filter(|record| record.serves_spa);
    let record_port = board.map(|record| record.port);
    let own = Some(own_port).filter(|port| Some(*port) != record_port);
    for port in record_port.into_iter().chain(own) {
        let Some(pid) = health(port) else { continue };
        let verified = owner(port).is_some_and(|os| os.pid == pid && os.current_user);
        let token = board
            .filter(|record| verified && record.port == port && record.pid == pid)
            .map(|record| record.token.clone());
        return Probe::Running(RunningBoard { port, pid, token });
    }
    Probe::Free
}

/// Reads `server.json` content; `None` when a contact field is missing or invalid.
pub fn parse_record(text: &str) -> Option<ServerRecord> {
    let value: Value = serde_json::from_str(text).ok()?;
    let port = u16::try_from(value.get("port")?.as_u64()?)
        .ok()
        .filter(|port| *port > 0)?;
    let pid = u32::try_from(value.get("pid")?.as_u64()?)
        .ok()
        .filter(|pid| *pid > 0)?;
    let token = value
        .get("token")?
        .as_str()
        .filter(|token| !token.is_empty())?;
    // A record without the field predates it: its token is not trusted for a board URL.
    let serves_spa = value
        .get("servesSpa")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(ServerRecord {
        port,
        pid,
        token: token.to_owned(),
        serves_spa,
    })
}

/// The pid from a raw `GET /api/health` HTTP reply (`200`, `status: "ok"`).
pub fn parse_health(reply: &[u8]) -> Option<u32> {
    let split = reply.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&reply[..split]).ok()?;
    let mut status_line = head.lines().next()?.split_whitespace();
    if !status_line.next()?.starts_with("HTTP/1.") || status_line.next()? != "200" {
        return None;
    }
    let body: Value = serde_json::from_slice(&reply[split + 4..]).ok()?;
    if body.get("status")?.as_str()? != "ok" {
        return None;
    }
    u32::try_from(body.get("pid")?.as_u64()?).ok()
}

/// Asks `http://127.0.0.1:<port>/api/health`; the pid of the board, if one answers.
/// Gives up after `HEALTH_DEADLINE` in total, not per read.
pub fn health_pid(port: u16) -> Option<u32> {
    let deadline = Instant::now() + HEALTH_DEADLINE;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).ok()?;
    stream.set_write_timeout(Some(time_left(deadline)?)).ok()?;
    let request =
        format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut reply = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        stream.set_read_timeout(Some(time_left(deadline)?)).ok()?;
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        reply.extend_from_slice(chunk.get(..read)?);
        if reply.len() > MAX_REPLY {
            return None;
        }
    }
    parse_health(&reply)
}

/// Time until `deadline`; `None` once it passed (a zero timeout is invalid).
fn time_left(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
}

/// `<home>/.pixel-agents/server.json`, if present and valid.
pub fn read_record(home: &Path) -> Option<ServerRecord> {
    let path = SERVER_JSON
        .iter()
        .fold(home.to_path_buf(), |path, part| path.join(part));
    parse_record(&std::fs::read_to_string(path).ok()?)
}

/// Reads `server.json` under `home` and asks the ports it names.
pub fn probe(home: &Path, own_port: u16) -> Probe {
    decide(
        read_record(home).as_ref(),
        own_port,
        health_pid,
        owner::listen_owner,
    )
}

impl Probe {
    /// The board that answered, if any.
    pub fn running(&self) -> Option<&RunningBoard> {
        match self {
            Self::Free => None,
            Self::Running(board) => Some(board),
        }
    }
}

impl RunningBoard {
    /// The URL the window opens; carries the token only when it is known.
    /// Never log it.
    pub fn url(&self) -> String {
        match &self.token {
            Some(token) => format!("http://127.0.0.1:{}/?token={token}", self.port),
            None => format!("http://127.0.0.1:{}/", self.port),
        }
    }

    /// Whether the URL is privileged (carries the token).
    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    /// Whether the app may offer to stop it: the same owner check as the token.
    pub fn can_stop(&self) -> bool {
        self.token.is_some()
    }
}

impl std::fmt::Debug for ServerRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerRecord")
            .field("port", &self.port)
            .field("pid", &self.pid)
            .field("serves_spa", &self.serves_spa)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for RunningBoard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunningBoard")
            .field("port", &self.port)
            .field("pid", &self.pid)
            .field("has_token", &self.has_token())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: u16 = 3197;

    fn record(port: u16, pid: u32, serves_spa: bool) -> ServerRecord {
        ServerRecord {
            port,
            pid,
            token: "tok-123".to_owned(),
            serves_spa,
        }
    }

    fn silent(_: u16) -> Option<u32> {
        None
    }

    fn unknown(_: u16) -> Option<Owner> {
        None
    }

    /// The OS says `pid` of the current user owns every port.
    fn mine(pid: u32) -> impl Fn(u16) -> Option<Owner> {
        move |_| {
            Some(Owner {
                pid,
                current_user: true,
            })
        }
    }

    fn token_url_with_owner(owner: Option<Owner>) -> Option<String> {
        decide(Some(&record(OWN, 42, true)), OWN, |_| Some(42), |_| owner)
            .running()
            .map(RunningBoard::url)
    }

    #[test]
    fn a_verified_board_can_be_stopped() {
        let probe = decide(Some(&record(OWN, 42, true)), OWN, |_| Some(42), mine(42));
        assert_eq!(probe.running().map(RunningBoard::can_stop), Some(true));
    }

    #[test]
    fn a_board_whose_socket_owner_differs_cannot_be_stopped() {
        let probe = decide(Some(&record(OWN, 42, true)), OWN, |_| Some(42), mine(99));
        assert_eq!(probe.running().map(RunningBoard::can_stop), Some(false));
    }

    #[test]
    fn a_record_match_is_not_trusted_when_another_process_owns_the_socket() {
        let owner = Some(Owner {
            pid: 99,
            current_user: true,
        });
        assert_eq!(
            token_url_with_owner(owner).as_deref(),
            Some("http://127.0.0.1:3197/")
        );
    }

    #[test]
    fn a_record_match_is_not_trusted_when_the_owner_is_another_user() {
        let owner = Some(Owner {
            pid: 42,
            current_user: false,
        });
        assert_eq!(
            token_url_with_owner(owner).as_deref(),
            Some("http://127.0.0.1:3197/")
        );
    }

    #[test]
    fn a_record_match_is_not_trusted_when_the_socket_owner_is_unknown() {
        assert_eq!(
            token_url_with_owner(None).as_deref(),
            Some("http://127.0.0.1:3197/")
        );
    }

    #[test]
    fn nothing_running_means_start() {
        assert_eq!(decide(None, OWN, silent, unknown), Probe::Free);
    }

    #[test]
    fn a_stale_record_whose_port_is_silent_means_start() {
        assert_eq!(
            decide(Some(&record(OWN, 42, true)), OWN, silent, unknown),
            Probe::Free
        );
    }

    #[test]
    fn a_live_board_matching_the_record_is_offered_with_its_token() {
        let probe = decide(Some(&record(OWN, 42, true)), OWN, |_| Some(42), mine(42));
        assert_eq!(
            probe.running().map(RunningBoard::url).as_deref(),
            Some("http://127.0.0.1:3197/?token=tok-123")
        );
    }

    #[test]
    fn a_live_board_on_another_port_from_the_record_is_offered() {
        let probe = decide(
            Some(&record(4000, 7, true)),
            OWN,
            |port| (port == 4000).then_some(7),
            mine(7),
        );
        assert_eq!(
            probe.running().map(|board| (board.port, board.pid)),
            Some((4000, 7))
        );
    }

    #[test]
    fn a_different_process_on_the_record_port_gets_no_token() {
        let probe = decide(Some(&record(OWN, 42, true)), OWN, |_| Some(99), mine(99));
        assert_eq!(
            probe.running().map(RunningBoard::url).as_deref(),
            Some("http://127.0.0.1:3197/")
        );
    }

    #[test]
    fn a_board_on_our_port_without_a_record_is_offered_without_token() {
        let probe = decide(None, OWN, |port| (port == OWN).then_some(5), mine(5));
        assert_eq!(
            probe.running().map(|board| (board.pid, board.url())),
            Some((5, "http://127.0.0.1:3197/".to_owned()))
        );
    }

    #[test]
    fn an_embedded_vscode_record_is_not_a_board() {
        let probe = decide(
            Some(&record(5555, 42, false)),
            OWN,
            |port| (port == 5555).then_some(42),
            mine(42),
        );
        assert_eq!(probe, Probe::Free);
    }

    #[test]
    fn parses_the_server_json_written_by_node() {
        let text =
            r#"{"port":3197,"pid":42,"token":"abc","startedAt":1,"servesSpa":true,"protocol":1}"#;
        assert_eq!(
            parse_record(text).map(|r| (r.port, r.pid, r.serves_spa)),
            Some((3197, 42, true))
        );
    }

    #[test]
    fn rejects_a_record_without_a_token() {
        assert_eq!(parse_record(r#"{"port":3197,"pid":42,"token":""}"#), None);
    }

    #[test]
    fn rejects_a_record_with_port_zero() {
        assert_eq!(parse_record(r#"{"port":0,"pid":42,"token":"abc"}"#), None);
    }

    #[test]
    fn reads_the_pid_from_a_health_reply() {
        let reply = b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{\"status\":\"ok\",\"uptime\":3,\"pid\":42}";
        assert_eq!(parse_health(reply), Some(42));
    }

    #[test]
    fn a_non_200_health_reply_is_not_a_board() {
        let reply = b"HTTP/1.1 404 Not Found\r\n\r\n{\"status\":\"ok\",\"pid\":42}";
        assert_eq!(parse_health(reply), None);
    }

    #[test]
    fn a_health_reply_without_status_ok_is_not_a_board() {
        let reply = b"HTTP/1.1 200 OK\r\n\r\n{\"pid\":42}";
        assert_eq!(parse_health(reply), None);
    }

    #[test]
    fn debug_output_never_shows_the_token() {
        let probe = decide(Some(&record(OWN, 42, true)), OWN, |_| Some(42), mine(42));
        let shown = format!("{probe:?} {:?}", record(OWN, 42, true));
        assert!(!shown.contains("tok-123"));
    }

    #[test]
    fn a_reply_dribbled_byte_by_byte_is_cut_at_the_total_deadline() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            // Each byte comes well within any per-read timeout, for 8 s.
            for _ in 0..80 {
                if socket.write_all(b" ").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let started = std::time::Instant::now();
        let answer = health_pid(port);
        let took = started.elapsed();
        assert!(
            answer.is_none() && took < Duration::from_secs(4),
            "{took:?}"
        );
    }

    #[test]
    fn health_of_a_closed_port_is_none() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert_eq!(health_pid(port), None);
    }
}
