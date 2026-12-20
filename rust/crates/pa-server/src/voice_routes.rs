//! The voice routes under `--engine rust` (task 3.10 c): `POST /api/voice/transcribe` and
//! `POST /api/voice/capture`, a port of `server/src/voice/voiceRoutes.ts` with the `rustVoice`
//! stub (`server/src/rust/services.ts:180-214`): the `voice` slice holds the Groq key (never
//! logged, never returned) and runs cua-driver; this side keeps the temp files and `spokenText`.
//!
//! Scope: one [`VoiceRoutes`] per board process; one temp file per request, removed
//! before the reply.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::LazyLock;
use std::time::Duration;

use pa_rpc::RpcError;
use regex::Regex;
use serde_json::{Value, json};

use crate::company::services::Services;

/// Groq's free tier takes files up to 25 MB (`MAX_AUDIO_BYTES`).
pub const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;
/// `VOICE_NO_KEY_REASON`.
pub const NO_KEY_REASON: &str = "Chưa có GROQ_API_KEY: tạo key ở console.groq.com/keys, đặt biến môi trường User GROQ_API_KEY rồi bấm mic lại.";
/// The empty-audio refusal.
pub const NO_AUDIO_REASON: &str = "Không nhận được âm thanh.";
const TRANSCRIBE_FAILED: &str = "Không chép được giọng nói.";
const CAPTURE_FAILED: &str = "Không chụp được màn hình.";
/// The stub's deadlines: Rust's own limits plus a margin.
const TRANSCRIBE_DEADLINE: Duration = Duration::from_secs(70);
const CAPTURE_DEADLINE: Duration = Duration::from_secs(25);
/// Above this, Whisper itself judges a segment to hold no speech.
const NO_SPEECH_LIMIT: f64 = 0.5;

/// Whole sentences Whisper writes over silence (`SILENCE_OUTROS`).
static SILENCE_OUTROS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)^(hãy )?(subscribe|đăng ký) cho kênh\b.{0,60}$",
        r"(?i)^.{0,20}(để )?(không|đừng) bỏ lỡ những video.{0,30}$",
        r"(?i)^cảm ơn các bạn đã (theo dõi|xem|lắng nghe).{0,30}$",
        r"(?i)^(subtitles by|phụ đề bởi).{0,40}$",
        r"(?i)^lập trình[\s:.]*$",
    ]
    .iter()
    .filter_map(|pattern| Regex::new(pattern).ok())
    .collect()
});

/// `spokenText`: what was said, or empty when every segment is speechless or the whole
/// transcript is a known outro.
#[must_use]
pub fn spoken_text(body: &Value) -> String {
    let segments = body["segments"].as_array().cloned().unwrap_or_default();
    let texts: Vec<&str> = segments
        .iter()
        .filter_map(|s| s["text"].as_str())
        .map(str::trim)
        .collect();
    let joined = if texts.is_empty() {
        body["text"].as_str().unwrap_or_default().to_owned()
    } else {
        texts.join(" ")
    };
    let text = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    let speechless = !segments.is_empty()
        && segments.iter().all(|s| {
            s["no_speech_prob"]
                .as_f64()
                .is_some_and(|p| p > NO_SPEECH_LIMIT)
        });
    if speechless || SILENCE_OUTROS.iter().any(|outro| outro.is_match(&text)) {
        String::new()
    } else {
        text
    }
}

/// The message a rejected stub call carries.
fn reason(error: &RpcError, fallback: &str) -> String {
    match error {
        RpcError::Service { message, .. } if !message.is_empty() => message.clone(),
        RpcError::Service { .. } => fallback.to_owned(),
        other => other.to_string(),
    }
}

fn temp_file(prefix: &str, suffix: &str) -> std::io::Result<PathBuf> {
    let id = crate::discovery::random_uuid()?;
    Ok(std::env::temp_dir().join(format!("{prefix}{id}{suffix}")))
}

/// Removes the file when dropped, whatever happened.
struct Removed(PathBuf);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Owner-only and never an existing file: the recording is the user's voice.
async fn write_private(file: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt as _;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut handle = options.open(file).await?;
    handle.write_all(bytes).await?;
    handle.flush().await
}

/// The voice routes of one board.
#[derive(Debug)]
pub struct VoiceRoutes {
    services: Arc<Services>,
}

impl VoiceRoutes {
    /// The routes over the in-process `voice` slice.
    #[must_use]
    pub fn new(services: Arc<Services>) -> Self {
        Self { services }
    }

    /// `POST /api/voice/transcribe` with the audio already read: status and JSON body.
    pub async fn transcribe(&self, audio: &[u8], content_type: &str) -> (u16, Value) {
        if audio.is_empty() {
            return (400, json!({ "error": NO_AUDIO_REASON }));
        }
        match self.transcribe_file(audio, content_type).await {
            Ok(None) => (503, json!({ "error": NO_KEY_REASON })),
            Ok(Some(text)) => {
                // Only sizes are logged: the words are the user's.
                println!(
                    "[Pixel Agents] voice transcribed: {} audio bytes, {} text chars",
                    audio.len(),
                    text.chars().count()
                );
                (200, json!({ "text": text }))
            }
            Err(reason) => {
                eprintln!(
                    "[Pixel Agents] voice transcribe failed: {} audio bytes: {reason}",
                    audio.len()
                );
                (502, json!({ "error": reason }))
            }
        }
    }

    async fn transcribe_file(
        &self,
        audio: &[u8],
        content_type: &str,
    ) -> Result<Option<String>, String> {
        let file = temp_file("board-voice-", "").map_err(|_| TRANSCRIBE_FAILED.to_owned())?;
        write_private(&file, audio)
            .await
            .map_err(|_| TRANSCRIBE_FAILED.to_owned())?;
        let _removed = Removed(file.clone());
        let params = json!([file.to_string_lossy(), content_type]);
        let body = self
            .services
            .call("voice.transcribe", params, TRANSCRIBE_DEADLINE)
            .await
            .map_err(|e| reason(&e, TRANSCRIBE_FAILED))?;
        let Some(body) = body.as_str() else {
            return Ok(None);
        };
        let parsed: Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
        Ok(Some(spoken_text(&parsed)))
    }

    /// `POST /api/voice/capture`: the PNG, or the reason it failed.
    ///
    /// # Errors
    /// The slice's reason (the user reads it).
    pub async fn capture(&self) -> Result<Vec<u8>, String> {
        let file = temp_file("board-capture-", ".png").map_err(|_| CAPTURE_FAILED.to_owned())?;
        let _removed = Removed(file.clone());
        self.services
            .call(
                "voice.captureScreen",
                json!([file.to_string_lossy()]),
                CAPTURE_DEADLINE,
            )
            .await
            .map_err(|e| reason(&e, CAPTURE_FAILED))?;
        tokio::fs::read(&file).await.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_text_joins_segments_and_drops_silence() {
        assert_eq!(
            spoken_text(
                &json!({ "segments": [{ "text": " xin  chào ", "no_speech_prob": 0.1 }, { "text": "bạn", "no_speech_prob": 0.9 }] })
            ),
            "xin chào bạn"
        );
        assert_eq!(
            spoken_text(&json!({ "segments": [{ "text": "a", "no_speech_prob": 0.6 }] })),
            ""
        );
        assert_eq!(
            spoken_text(&json!({ "text": "Hãy subscribe cho kênh Ghiền Mì Gõ" })),
            ""
        );
        assert_eq!(spoken_text(&json!({ "text": " Lập trình: " })), "");
        assert_eq!(
            spoken_text(&json!({ "text": "thêm nút đăng ký kênh" })),
            "thêm nút đăng ký kênh"
        );
        assert_eq!(spoken_text(&json!(null)), "");
    }
}
