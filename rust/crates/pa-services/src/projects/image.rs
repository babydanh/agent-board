//! Port of `imageSave.ts`: an image pasted or dropped into the prompt box, kept on disk under
//! `~/.pixel-agents/attachments` with a name the board picks (never the browser's). For a prompt
//! going to a cloud machine it is kept there too, and the path answered is the machine's.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD_NO_PAD};
use serde_json::Value;

use crate::fleet::hub::random_uuid;
use crate::ledger::text::{iso_time, now_ms};

use super::config::LAYOUT_FILE_DIR;
use super::error::ProjectError;
use super::replies::text;

/// Largest image the box keeps, decoded: 10 MiB.
pub(crate) const PROMPT_IMAGE_MAX_BYTES: usize = 10 * 1024 * 1024;
/// `IMAGE_UPLOAD_KEEP_DAYS`.
const KEEP_DAYS: u64 = 7;

const BAD_TYPE: &str = "Chỉ nhận ảnh PNG, JPEG, GIF hoặc WebP.";
const BAD_DATA: &str = "Dữ liệu ảnh không hợp lệ.";
const TOO_LARGE: &str = "Ảnh lớn hơn 10 MB.";

/// What `Buffer.from(text, 'base64')` accepts here: any padding, trailing bits ignored.
const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// `defaultAttachmentDir` under `home`.
pub(crate) fn attachment_dir(home: &Path) -> PathBuf {
    home.join(LAYOUT_FILE_DIR).join("attachments")
}

fn extension(media_type: Option<&str>) -> Option<&'static str> {
    match media_type? {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// The image's bytes, when the payload is base64 that reads back as itself.
fn decode(data: &str) -> Option<Vec<u8>> {
    let bare = data.trim_end_matches('=');
    let bytes = LENIENT.decode(bare).ok()?;
    // Node drops what is not base64; a payload that does not round-trip is refused.
    (!bytes.is_empty() && STANDARD_NO_PAD.encode(&bytes) == bare).then_some(bytes)
}

/// `savePromptImage`: writes the image and returns its absolute path.
pub(crate) async fn save_prompt_image(msg: &Value, dir: &Path) -> Result<PathBuf, ProjectError> {
    let extension =
        extension(text(msg, "mediaType")).ok_or_else(|| ProjectError::user(BAD_TYPE))?;
    let data = text(msg, "dataBase64").ok_or_else(|| ProjectError::user(BAD_DATA))?;
    let bytes = decode(data).ok_or_else(|| ProjectError::user(BAD_DATA))?;
    if bytes.len() > PROMPT_IMAGE_MAX_BYTES {
        return Err(ProjectError::user(TOO_LARGE));
    }
    tokio::fs::create_dir_all(dir).await?;
    let stamp: String = iso_time(now_ms())
        .chars()
        .take(19)
        .filter(char::is_ascii_digit)
        .collect();
    let id = random_uuid();
    let file = dir.join(format!("{stamp}-{}.{extension}", &id[..8]));
    tokio::fs::write(&file, &bytes).await?;
    prune_old_images(dir).await;
    Ok(file)
}

/// `/^\d{14}-[0-9a-f]{8}\.(?:png|jpg|gif|webp)$/`.
fn is_saved_image(name: &str) -> bool {
    let Some((stem, extension)) = name.split_once('.') else {
        return false;
    };
    let Some((stamp, id)) = stem.split_once('-') else {
        return false;
    };
    stamp.len() == 14
        && stamp.bytes().all(|b| b.is_ascii_digit())
        && id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && ["png", "jpg", "gif", "webp"].contains(&extension)
}

/// Removes images this board saved more than a week ago; other files stay, and a failure
/// never fails the save.
async fn prune_old_images(dir: &Path) {
    let Some(cutoff) = SystemTime::now().checked_sub(Duration::from_secs(KEEP_DAYS * 24 * 60 * 60))
    else {
        return;
    };
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if !is_saved_image(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let modified = entry.metadata().await.and_then(|meta| meta.modified());
        if modified.is_ok_and(|at| at < cutoff) {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}
