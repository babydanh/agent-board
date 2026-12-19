//! Voice: speech to text through Groq and a screen capture through cua-driver
//! (port of the functions `server/src/voice/voiceRoutes.ts` runs; the routes
//! themselves stay in Node until P3).
//!
//! Bytes never travel on the RPC stream (design §5.8.6): Node writes the
//! audio to a private temp file and passes its path, and names the temp file
//! cua-driver writes the capture to. Node names both, so its `finally`
//! removes them even when Rust's reply never arrives. Reading the
//! Groq key and calling Groq are one call, so the key never leaves this
//! process; nothing here logs the key, the audio or the words.
//!
//! Programs, argv and the Groq form are Node's, so the conformance suite
//! `server/__tests__/conformance/voice.test.ts` and the contract fakes
//! (`reg`, `cua-driver`) apply to both. Groq's reply body goes back to Node
//! as text, where `spokenText` drops what Whisper writes over silence.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pa_rpc::{BoxFuture, RpcError, Service};
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};
use tokio::process::Command;

use crate::Settings;
use crate::usage::runner::read_capped;

/// RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token of this service.
pub const NAME: &str = "voice";

/// Groq's transcription endpoint.
pub const GROQ_TRANSCRIBE_URL: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
const GROQ_MODEL: &str = "whisper-large-v3-turbo";
const GROQ_KEY_NAME: &str = "GROQ_API_KEY";
const GROQ_KEY_PREFIX: &str = "gsk_";
/// Whisper writes English dev words said in a Vietnamese sentence by sound;
/// naming them steers it (the same text as `voiceRoutes.ts` `WHISPER_VOCABULARY`).
const WHISPER_VOCABULARY: &str = "Lập trình: commit, push, merge, rebase, branch, worktree, pull request, deploy, staging, production, repo, Board, agent, omp, Claude, API, backend, frontend, component, test, build, bug, fix, refactor.";
/// `maxBuffer` of Node's voice `execFile`, per stream; also the most of Groq's reply read.
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const GROQ_TOO_LARGE: &str = "Groq trả về quá nhiều dữ liệu.";
/// UTF-16 units of Groq's error body kept in the message, as `slice(0, 300)` does.
const GROQ_DETAIL_UNITS: usize = 300;

/// Longest Groq call.
pub const TRANSCRIBE_TIMEOUT: Duration = Duration::from_mins(1);
/// Longest cua-driver capture.
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(20);
const REG_TIMEOUT: Duration = Duration::from_secs(5);
/// Long edge of the screen PNG: enough to read UI text, small enough to attach.
const CAPTURE_MAX_DIMENSION: u32 = 1920;
const CAPTURE_PROGRAM: &str = "cua-driver";

/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The error class Node rebuilds failures into (a plain `Error`: the route
/// shows its message).
const ERROR_CLASS: &str = "Error";

/// A failure the board shows as it stands.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct VoiceError(String);

impl From<VoiceError> for RpcError {
    fn from(error: VoiceError) -> Self {
        RpcError::service(ERROR_CLASS, None, error.0)
    }
}

/// The voice service.
#[derive(Debug, Clone)]
pub struct Voice {
    groq_url: String,
    reg: PathBuf,
}

impl Default for Voice {
    fn default() -> Self {
        Self::new()
    }
}

impl Voice {
    /// The production service, talking to Groq.
    #[must_use]
    pub fn new() -> Self {
        Self::with_settings(&Settings::default())
    }

    /// A service using `settings` (tests send the audio to a fake Groq on loopback).
    #[must_use]
    pub fn with_settings(settings: &Settings) -> Self {
        Self {
            groq_url: settings.groq_url.clone(),
            reg: settings.reg.clone(),
        }
    }

    /// Groq's reply body for the audio in `path`, or `None` when no Groq key
    /// is set (then Groq is never called).
    ///
    /// # Errors
    /// The audio file cannot be read, Groq cannot be reached, or Groq answers
    /// with an error status.
    pub async fn transcribe(
        &self,
        path: &Path,
        content_type: &str,
    ) -> Result<Option<String>, VoiceError> {
        let Some(key) = groq_key(&self.reg).await else {
            return Ok(None);
        };
        let audio = tokio::fs::read(path)
            .await
            .map_err(|_| VoiceError("Không đọc được âm thanh.".to_owned()))?;
        self.post(audio, content_type, &key).await.map(Some)
    }

    async fn post(
        &self,
        audio: Vec<u8>,
        content_type: &str,
        key: &str,
    ) -> Result<String, VoiceError> {
        let file = Part::bytes(audio)
            .file_name(format!("prompt.{}", audio_extension(content_type)))
            .mime_str(content_type)
            .map_err(|_| VoiceError(format!("Kiểu âm thanh không hợp lệ: {content_type}")))?;
        let form = Form::new()
            .part("file", file)
            .text("model", GROQ_MODEL)
            .text("language", "vi")
            // Segments carry no_speech_prob, read by spokenText in Node.
            .text("response_format", "verbose_json")
            .text("temperature", "0")
            .text("prompt", WHISPER_VOCABULARY);
        let response = http_client()?
            .post(&self.groq_url)
            .bearer_auth(key)
            .multipart(form)
            .send()
            .await
            .map_err(|error| fetch_failure(&error))?;
        let status = response.status();
        let body = capped_body(response).await?;
        if !status.is_success() {
            // Groq's error body names the problem (bad key, rate limit); it never echoes the key.
            return Err(VoiceError(format!(
                "Groq trả lỗi {}: {}",
                status.as_u16(),
                groq_detail(&body)
            )));
        }
        Ok(body)
    }

    /// Captures the whole screen into `file` (named by Node, which reads and
    /// removes it). On failure, or when this future is dropped because Node
    /// went away, no file is left.
    ///
    /// # Errors
    /// cua-driver is missing, fails or runs past [`CAPTURE_TIMEOUT`].
    pub async fn capture_screen(&self, file: &Path) -> Result<(), VoiceError> {
        let partial = PartialFile::new(file);
        run(CAPTURE_PROGRAM, &capture_args(file), CAPTURE_TIMEOUT).await?;
        owner_only(file);
        partial.keep();
        Ok(())
    }
}

impl Service for Voice {
    fn call(&self, method: &str, params: Value) -> BoxFuture<Result<Value, RpcError>> {
        let voice = self.clone();
        match method {
            "transcribe" => Box::pin(async move {
                let (path, content_type) = transcribe_params(&params)?;
                let body = voice.transcribe(Path::new(&path), &content_type).await?;
                Ok(body.map_or(Value::Null, Value::String))
            }),
            "captureScreen" => Box::pin(async move {
                let file = capture_params(&params)?;
                voice.capture_screen(&file).await?;
                Ok(Value::Null)
            }),
            other => {
                let missing = RpcError::MethodNotFound(other.to_owned());
                Box::pin(async move { Err(missing) })
            }
        }
    }
}

/// `[path, contentType]`, as the stub sends them.
fn transcribe_params(params: &Value) -> Result<(String, String), RpcError> {
    let text = |index: usize| params.get(index).and_then(Value::as_str).map(str::to_owned);
    match (text(0), text(1)) {
        (Some(path), Some(content_type)) => Ok((path, content_type)),
        _ => Err(RpcError::InvalidParams(
            "transcribe takes [path, contentType]".to_owned(),
        )),
    }
}

/// `[path]`: the absolute `board-capture-*.png` Node named for the capture.
fn capture_params(params: &Value) -> Result<PathBuf, RpcError> {
    let file = params.get(0).and_then(Value::as_str).map(PathBuf::from);
    match file {
        Some(file) if file.is_absolute() && is_capture_name(&file) => Ok(file),
        _ => Err(RpcError::InvalidParams(
            "captureScreen takes [absolute path of a board-capture-*.png]".to_owned(),
        )),
    }
}

fn is_capture_name(file: &Path) -> bool {
    file.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("board-capture-"))
        && file
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
}

/// A capture file that is removed when dropped unless kept: a failed capture,
/// or one whose call Node abandoned, leaves no partly written screen behind.
struct PartialFile<'a> {
    file: &'a Path,
    keep: bool,
}

impl<'a> PartialFile<'a> {
    fn new(file: &'a Path) -> Self {
        Self { file, keep: false }
    }

    fn keep(mut self) {
        self.keep = true;
    }
}

impl Drop for PartialFile<'_> {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(self.file);
        }
    }
}

/// A Groq key looks like `gsk_…`; a placeholder such as `<key>` counts as no key.
fn is_groq_key(value: &str) -> bool {
    value
        .strip_prefix(GROQ_KEY_PREFIX)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The process env first; on Windows a key set as a User variable after the
/// board started is read from the registry (with `reg`) on every call, so a
/// corrected key works without a restart.
async fn groq_key(reg: &Path) -> Option<String> {
    let from_env = std::env::var(GROQ_KEY_NAME).ok();
    if let Some(key) = from_env
        .as_deref()
        .map(str::trim)
        .filter(|key| is_groq_key(key))
    {
        return Some(key.to_owned());
    }
    if !cfg!(windows) {
        return None;
    }
    let args = ["query", r"HKCU\Environment", "/v", GROQ_KEY_NAME].map(str::to_owned);
    let output = run(&reg.to_string_lossy(), &args, REG_TIMEOUT).await.ok()?;
    registry_key(&output)
}

/// The value of `GROQ_API_KEY` in `reg query` output, when it has a key's shape
/// (`GROQ_API_KEY\s+REG_\w+\s+(\S+)`, first match, as in Node).
fn registry_key(output: &str) -> Option<String> {
    output
        .match_indices(GROQ_KEY_NAME)
        .find_map(|(at, _)| registry_value(&output[at + GROQ_KEY_NAME.len()..]))
        .filter(|value| is_groq_key(value))
}

/// `\s+REG_\w+\s+(\S+)` at the start of `rest`.
fn registry_value(rest: &str) -> Option<String> {
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut tokens = rest.split_whitespace();
    let kind = tokens.next()?.strip_prefix("REG_")?;
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if kind.is_empty() || !kind.chars().all(word) {
        return None;
    }
    tokens.next().map(str::to_owned)
}

/// The file extension Groq sees, from the recorder's content type.
fn audio_extension(content_type: &str) -> &'static str {
    ["ogg", "mp4", "wav"]
        .into_iter()
        .find(|name| content_type.contains(name))
        .unwrap_or("webm")
}

/// The first [`GROQ_DETAIL_UNITS`] UTF-16 units of `body`, whole characters only.
fn groq_detail(body: &str) -> String {
    let mut units = 0;
    body.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= GROQ_DETAIL_UNITS
        })
        .collect()
}

/// cua-driver's argv for a capture into `file`; the JSON is Node's `JSON.stringify`.
fn capture_args(file: &Path) -> [String; 3] {
    let request = json!({
        "max_image_dimension": CAPTURE_MAX_DIMENSION,
        "screenshot_out_file": file.to_string_lossy(),
    });
    [
        "call".to_owned(),
        "get_desktop_state".to_owned(),
        request.to_string(),
    ]
}

/// What Node's `execFile` rejects with when a program exits non-zero.
fn command_failed(program: &str, args: &[String], stderr: &[u8]) -> String {
    let mut message = format!("Command failed: {program}");
    for arg in args {
        let _ = write!(message, " {arg}");
    }
    format!("{message}\n{}", String::from_utf8_lossy(stderr))
}

/// Groq's reply body, read up to [`MAX_OUTPUT_BYTES`].
async fn capped_body(mut response: reqwest::Response) -> Result<String, VoiceError> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| fetch_failure(&error))?
    {
        if body.len() + chunk.len() > MAX_OUTPUT_BYTES {
            return Err(VoiceError(GROQ_TOO_LARGE.to_owned()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Runs `program` with `args` (no shell, no console window) and returns its stdout.
async fn run(program: &str, args: &[String], timeout: Duration) -> Result<String, VoiceError> {
    run_capped(program, args, timeout, MAX_OUTPUT_BYTES).await
}

/// [`run`] with `cap` bytes per stream: past it the run fails as Node's `maxBuffer` does.
async fn run_capped(
    program: &str,
    args: &[String],
    timeout: Duration,
    cap: usize,
) -> Result<String, VoiceError> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let mut child = command
        .spawn()
        .map_err(|error| spawn_failure(program, &error))?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(VoiceError(format!("{program}: no output pipes")));
    };
    let cap = u64::try_from(cap).unwrap_or(u64::MAX);
    let work = async {
        tokio::join!(
            child.wait(),
            read_capped(stdout, cap),
            read_capped(stderr, cap)
        )
    };
    // Dropping `work` on timeout drops the child, and `kill_on_drop` ends it.
    let (status, out, err) = tokio::time::timeout(timeout, work)
        .await
        .map_err(|_| VoiceError(command_failed(program, args, b"")))?;
    let status = status.map_err(|error| VoiceError(format!("{program}: {error}")))?;
    for (stream, captured) in [("stdout", &out), ("stderr", &err)] {
        if captured.overflow {
            return Err(VoiceError(format!("{stream} maxBuffer length exceeded")));
        }
    }
    if status.success() {
        return Ok(out.text);
    }
    Err(VoiceError(command_failed(
        program,
        args,
        err.text.as_bytes(),
    )))
}

/// Node's spawn error text (`spawn cua-driver ENOENT` when it is not installed).
fn spawn_failure(program: &str, error: &io::Error) -> VoiceError {
    if error.kind() == io::ErrorKind::NotFound {
        return VoiceError(format!("spawn {program} ENOENT"));
    }
    VoiceError(format!("spawn {program} {error}"))
}

/// What Node's `fetch` rejects with.
fn fetch_failure(error: &reqwest::Error) -> VoiceError {
    let message = if error.is_timeout() {
        "The operation was aborted due to timeout"
    } else {
        "fetch failed"
    };
    VoiceError(message.to_owned())
}

/// A client with rustls over ring, no proxy (Node's `fetch` uses none) and the call timeout.
fn http_client() -> Result<reqwest::Client, VoiceError> {
    // Already installed (by an earlier call or the embedding app) is fine.
    install_ring_provider();
    reqwest::Client::builder()
        .no_proxy()
        .timeout(TRANSCRIBE_TIMEOUT)
        .build()
        .map_err(|_| VoiceError("fetch failed".to_owned()))
}

/// Makes ring the process's rustls provider unless one is set. ring builds
/// with the C compiler alone (aws-lc-rs also needs cmake/NASM on some hosts).
#[expect(
    deprecated,
    reason = "rustls 0.23.48 deprecated ring for lacking post-quantum key exchange; a classic TLS 1.3 call to Groq is fine until we move to aws-lc-rs"
)]
pub(crate) fn install_ring_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Restricts the capture to its owner (Windows temp dirs are per-user already).
#[cfg(unix)]
fn owner_only(file: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn owner_only(_file: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_shape_should_accept_a_groq_key() {
        assert!(is_groq_key("gsk_AbC123"));
    }

    #[test]
    fn key_shape_should_reject_a_placeholder() {
        assert!(!is_groq_key("<key>"));
    }

    #[test]
    fn key_shape_should_reject_an_empty_suffix() {
        assert!(!is_groq_key("gsk_"));
    }

    #[test]
    fn registry_key_should_be_read_from_reg_output() {
        let output = "\r\nHKEY_CURRENT_USER\\Environment\r\n    GROQ_API_KEY    REG_SZ    gsk_fromReg1\r\n\r\n";
        assert_eq!(registry_key(output), Some("gsk_fromReg1".to_owned()));
    }

    #[test]
    fn registry_key_should_skip_a_name_not_followed_by_a_type() {
        let output = "GROQ_API_KEY_OLD x\n    GROQ_API_KEY    REG_EXPAND_SZ    gsk_second2\n";
        assert_eq!(registry_key(output), Some("gsk_second2".to_owned()));
    }

    #[test]
    fn registry_key_should_be_none_for_a_placeholder_value() {
        let output = "    GROQ_API_KEY    REG_SZ    <key>\n";
        assert_eq!(registry_key(output), None);
    }

    #[test]
    fn extension_should_follow_the_content_type() {
        let names: Vec<&str> = ["audio/ogg;codecs=opus", "audio/mp4", "audio/wav", "audio/x"]
            .into_iter()
            .map(audio_extension)
            .collect();
        assert_eq!(names, ["ogg", "mp4", "wav", "webm"]);
    }

    #[test]
    fn groq_detail_should_keep_300_utf16_units() {
        let body = "x".repeat(299) + "😀tail";
        assert_eq!(groq_detail(&body), "x".repeat(299));
    }

    #[test]
    fn groq_detail_should_keep_a_short_body_whole() {
        assert_eq!(groq_detail("bad key"), "bad key");
    }

    #[test]
    fn capture_args_should_match_the_node_json() {
        let args = capture_args(Path::new("C:\\t\\board-capture-1.png"));
        assert_eq!(
            args,
            [
                "call",
                "get_desktop_state",
                r#"{"max_image_dimension":1920,"screenshot_out_file":"C:\\t\\board-capture-1.png"}"#
            ]
        );
    }

    #[test]
    fn command_failure_should_read_like_node_exec_file() {
        let message = command_failed(
            "cua-driver",
            &["call".to_owned(), "x".to_owned()],
            b"boom\n",
        );
        assert_eq!(message, "Command failed: cua-driver call x\nboom\n");
    }

    #[test]
    fn capture_params_should_refuse_a_missing_path() {
        let error = capture_params(&json!([])).unwrap_err();
        assert!(matches!(error, RpcError::InvalidParams(_)), "{error:?}");
    }

    #[test]
    fn capture_params_should_refuse_a_file_that_is_not_a_board_capture() {
        let file = std::env::temp_dir().join("notes.txt");
        let error = capture_params(&json!([file.to_string_lossy()])).unwrap_err();
        assert!(matches!(error, RpcError::InvalidParams(_)), "{error:?}");
    }

    #[test]
    fn capture_params_should_accept_the_file_node_named() {
        let file = std::env::temp_dir().join("board-capture-1.png");
        assert_eq!(
            capture_params(&json!([file.to_string_lossy()])).ok(),
            Some(file)
        );
    }

    #[test]
    fn partial_file_should_be_removed_when_dropped() {
        let file = std::env::temp_dir().join("board-capture-drop-test.png");
        std::fs::write(&file, b"partial").unwrap();
        drop(PartialFile::new(&file));
        assert!(!file.exists());
    }

    #[test]
    fn partial_file_should_stay_once_kept() {
        let file = std::env::temp_dir().join("board-capture-keep-test.png");
        std::fs::write(&file, b"whole").unwrap();
        PartialFile::new(&file).keep();
        let kept = file.exists();
        let _ = std::fs::remove_file(&file);
        assert!(kept);
    }

    fn test_exe() -> String {
        std::env::current_exe().map_or_else(
            |_| String::new(),
            |path| path.to_string_lossy().into_owned(),
        )
    }

    #[tokio::test]
    async fn run_should_fail_like_node_when_stdout_passes_the_cap() {
        let args = ["--list".to_owned()];
        let error = run_capped(&test_exe(), &args, Duration::from_secs(30), 16)
            .await
            .unwrap_err();
        assert_eq!(error.0, "stdout maxBuffer length exceeded");
    }

    #[tokio::test]
    async fn run_should_return_stdout_under_the_cap() {
        let args = ["--list".to_owned()];
        let stdout = run(&test_exe(), &args, Duration::from_secs(30))
            .await
            .unwrap();
        assert!(stdout.contains(": test"));
    }

    /// Answers one HTTP request on loopback with `body`, after reading the whole request.
    async fn serve_once(body: Vec<u8>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/groq", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0_u8; 4096];
            loop {
                let read = socket.read(&mut chunk).await.unwrap();
                request.extend_from_slice(&chunk[..read]);
                if read == 0 || request_complete(&request) {
                    break;
                }
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(head.as_bytes()).await.unwrap();
            let _ = socket.write_all(&body).await;
        });
        url
    }

    fn request_complete(request: &[u8]) -> bool {
        let text = String::from_utf8_lossy(request);
        let Some(end) = text.find("\r\n\r\n") else {
            return false;
        };
        let length = text[..end]
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        request.len() >= end + 4 + length
    }

    #[tokio::test]
    async fn groq_body_over_the_cap_should_be_refused() {
        let url = serve_once(vec![b'x'; MAX_OUTPUT_BYTES + 1]).await;
        let error = Voice::with_settings(&Settings {
            groq_url: url,
            ..Settings::default()
        })
        .post(b"audio".to_vec(), "audio/webm", "gsk_test1")
        .await
        .unwrap_err();
        assert_eq!(error.0, GROQ_TOO_LARGE);
    }

    #[tokio::test]
    async fn groq_body_under_the_cap_should_be_returned() {
        let url = serve_once(br#"{"text":"ok"}"#.to_vec()).await;
        let body = Voice::with_settings(&Settings {
            groq_url: url,
            ..Settings::default()
        })
        .post(b"audio".to_vec(), "audio/webm", "gsk_test1")
        .await
        .unwrap();
        assert_eq!(body, r#"{"text":"ok"}"#);
    }

    #[tokio::test]
    async fn call_should_refuse_an_unknown_method() {
        let error = Voice::new().call("nope", Value::Null).await.unwrap_err();
        assert!(matches!(error, RpcError::MethodNotFound(_)), "{error:?}");
    }

    #[tokio::test]
    async fn transcribe_should_refuse_params_without_a_path() {
        let error = Voice::new()
            .call("transcribe", serde_json::json!([1, "audio/webm"]))
            .await
            .unwrap_err();
        assert!(matches!(error, RpcError::InvalidParams(_)), "{error:?}");
    }
}
