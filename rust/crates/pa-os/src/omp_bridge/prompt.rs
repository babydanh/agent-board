//! Prompt delivery, ported from ompBridge.ts sendPrompt: every image is validated before a
//! byte is written (media type, canonical base64, container signature, one attachment's
//! budget, the prompt's budget), and a payload above one frame travels as a digested chunk
//! sequence rather than being trimmed.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::json::{Obj, quote};
use super::{
    ATTACHMENT_MAX_BYTES, BridgeError, CHUNK_BYTES, MAX_FRAME_BYTES, MAX_PROMPT_IMAGE_BYTES,
    MAX_PROMPT_IMAGES, PROTOCOL_VERSION, text_of,
};

/// Media types the installed runtime accepts.
pub(crate) const IMAGE_MIME_TYPES: [&str; 4] =
    ["image/gif", "image/jpeg", "image/png", "image/webp"];

fn refused(code: &str, key: &str) -> BridgeError {
    BridgeError::new(code, text_of(key))
}

/// Validates every image of a prompt; returns how many it carries.
///
/// # Errors
/// The `CompanyError` Node throws for the first image that fails, before anything is written.
pub(crate) fn validate_images(images: Option<&Value>) -> Result<usize, BridgeError> {
    let Some(images) = images.and_then(Value::as_array) else {
        return Ok(0);
    };
    if images.len() > MAX_PROMPT_IMAGES {
        return Err(refused("omp_bridge_image_too_many", "image_too_many"));
    }
    let mut total = 0_usize;
    for image in images {
        let mime = image
            .get("mimeType")
            .and_then(Value::as_str)
            .filter(|mime| IMAGE_MIME_TYPES.contains(mime))
            .ok_or_else(|| {
                refused(
                    "omp_bridge_image_type_unsupported",
                    "image_type_unsupported",
                )
            })?;
        let bytes = image
            .get("data")
            .and_then(Value::as_str)
            .and_then(decode_image_bytes)
            .ok_or_else(|| refused("omp_bridge_image_data_malformed", "image_data_malformed"))?;
        if !matches_signature(mime, &bytes) {
            return Err(refused(
                "omp_bridge_image_mime_mismatch",
                "image_mime_mismatch",
            ));
        }
        if bytes.len() > ATTACHMENT_MAX_BYTES {
            return Err(refused("omp_bridge_image_too_large", "image_too_large"));
        }
        total += bytes.len();
    }
    if total > MAX_PROMPT_IMAGE_BYTES {
        return Err(refused(
            "omp_bridge_image_budget_exceeded",
            "image_budget_exceeded",
        ));
    }
    Ok(images.len())
}

/// The bytes of canonical base64, or None: re-encoding is the only check that says the string
/// really is the base64 of exactly these bytes.
fn decode_image_bytes(data: &str) -> Option<Vec<u8>> {
    if data.is_empty() || !data.len().is_multiple_of(4) {
        return None;
    }
    let body = data.trim_end_matches('=');
    let padding = data.len() - body.len();
    let alphabet = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/';
    if body.is_empty() || padding > 2 || !body.bytes().all(alphabet) {
        return None;
    }
    let bytes = STANDARD.decode(data).ok()?;
    (!bytes.is_empty() && STANDARD.encode(&bytes) == data).then_some(bytes)
}

/// Whether the bytes are the container the media type claims.
fn matches_signature(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice()),
        _ => false,
    }
}

/// What one prompt delivery writes.
pub(crate) struct PromptPayload<'a> {
    pub(crate) id: &'a str,
    pub(crate) text: &'a str,
    pub(crate) deliver_as: Option<&'a str>,
    /// The images as the caller sent them (raw JSON), when there are any.
    pub(crate) images: Option<&'a str>,
    pub(crate) image_count: usize,
}

/// The frames of one prompt: one frame when it fits, otherwise a chunk sequence.
pub(crate) fn payload(prompt: &PromptPayload<'_>) -> String {
    let images = prompt.images.filter(|_| prompt.image_count > 0);
    let mut single = Obj::new()
        .num("v", PROTOCOL_VERSION)
        .str("t", "prompt")
        .str("id", prompt.id)
        .str("text", prompt.text)
        .opt_str("deliverAs", prompt.deliver_as);
    if let Some(images) = images {
        single = single.raw("images", images);
    }
    let single = single.frame();
    if single.len() <= MAX_FRAME_BYTES {
        return single;
    }
    match images {
        None => chunk_sequence(prompt.id, prompt.text.as_bytes(), prompt.deliver_as, None),
        Some(images) => {
            let body = Obj::new()
                .num("v", PROTOCOL_VERSION)
                .str("text", prompt.text)
                .raw("images", images)
                .end();
            chunk_sequence(
                prompt.id,
                body.as_bytes(),
                prompt.deliver_as,
                Some(prompt.image_count),
            )
        }
    }
}

/// One body as begin, chunks and end frames the peer verifies end to end.
fn chunk_sequence(
    id: &str,
    body: &[u8],
    deliver_as: Option<&str>,
    structured: Option<usize>,
) -> String {
    let total = body.len() as u64;
    let mut begin = Obj::new()
        .num("v", PROTOCOL_VERSION)
        .str("t", "prompt_begin")
        .str("id", id)
        .num("totalBytes", total);
    if let Some(count) = structured {
        begin = begin
            .str("mode", "structured")
            .num("imageCount", count as u64);
    }
    let mut frames = begin.opt_str("deliverAs", deliver_as).frame();
    for (index, slice) in body.chunks(CHUNK_BYTES).enumerate() {
        let offset = (index * CHUNK_BYTES) as u64;
        let chunk = Obj::new()
            .num("v", PROTOCOL_VERSION)
            .str("t", "prompt_chunk")
            .str("id", id)
            .num("offset", offset)
            .str("data", &STANDARD.encode(slice));
        frames.push_str(&chunk.frame());
    }
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(body) {
        let _ = write!(digest, "{byte:02x}");
    }
    let end = Obj::new()
        .num("v", PROTOCOL_VERSION)
        .str("t", "prompt_end")
        .str("id", id)
        .num("totalBytes", total)
        .raw("digest", &quote(&digest));
    frames.push_str(&end.frame());
    frames
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{PromptPayload, decode_image_bytes, payload, validate_images};

    const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    #[test]
    fn base64_with_a_non_canonical_tail_is_refused() {
        assert!(decode_image_bytes("QUJD").is_some());
        assert!(decode_image_bytes("QUJ=").is_none());
        assert!(decode_image_bytes("QU JD").is_none());
    }

    #[test]
    fn an_image_whose_bytes_are_not_its_type_is_refused() {
        let images = json!([{"mimeType": "image/jpeg", "data": PNG_1X1}]);
        let error = validate_images(Some(&images)).err().map(|e| e.code);
        assert_eq!(error.as_deref(), Some("omp_bridge_image_mime_mismatch"));
    }

    #[test]
    fn a_small_prompt_is_one_frame_in_node_key_order() {
        let frame = payload(&PromptPayload {
            id: "p1",
            text: "hi",
            deliver_as: Some("steer"),
            images: None,
            image_count: 0,
        });
        assert_eq!(
            frame,
            "{\"v\":1,\"t\":\"prompt\",\"id\":\"p1\",\"text\":\"hi\",\"deliverAs\":\"steer\"}\n"
        );
    }

    #[test]
    fn a_long_prompt_becomes_a_chunk_sequence() {
        let text = "x".repeat(300 * 1024);
        let frames = payload(&PromptPayload {
            id: "p",
            text: &text,
            deliver_as: None,
            images: None,
            image_count: 0,
        });
        let kinds: Vec<&str> = frames
            .lines()
            .map(|line| {
                if line.contains("prompt_begin") {
                    "b"
                } else if line.contains("prompt_end") {
                    "e"
                } else {
                    "c"
                }
            })
            .collect();
        assert_eq!(kinds, vec!["b", "c", "c", "c", "c", "c", "e"]);
    }
}
