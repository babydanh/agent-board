//! F12: what only the desktop can do: the folder dialog, starting with the system, and images pasted
//! into a message, which the agent opens from the path in its text.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use pa_orchestra::contract::desktop::{
    Desktop, Picked, SaveImage, SavedImage, StartWithSystem as Turn,
};
use pa_rpc::BoxFuture;
use pa_services::folder_picker::{
    DialogLauncher, DialogRun, FolderPicker, PICK_TIMEOUT, PickError, dialog_command, run_dialog,
};
use serde_json::Value;
use tokio::process::Command;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};
use crate::discovery::{SERVER_JSON_DIR, random_uuid};

pub(super) const SPEC: Spec = Spec {
    name: "desktop",
    build: Some(build),
};

/// The variable the dialog's script reads its title from.
const TITLE_ENV: &str = "PIXEL_AGENTS_PICK_TITLE";
const TITLE: &str = "Chọn thư mục cho Orchestra";
/// Beside the images of the Board, under names of their own: each program removes only its own.
const IMAGE_FOLDER: &str = "attachments";
const IMAGE_PREFIX: &str = "orchestra-";
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
const KEEP_IMAGES: Duration = Duration::from_hours(7 * 24);

const NO_DIALOG: &str = "Máy này không có hộp chọn thư mục";
const NOT_HERE: &str = "Máy này chưa làm được việc đó";
const BAD_TYPE: &str = "Chỉ nhận ảnh PNG, JPEG, GIF hoặc WebP";
const TOO_LARGE: &str = "Ảnh lớn hơn 10 MB";
const NOT_SAVED: &str = "Không lưu được ảnh";

/// Whether the app starts when the user signs in. The desktop app brings it; it is off until the user
/// switches it on.
pub trait StartWithSystem: std::fmt::Debug + Send + Sync {
    /// Whether it is on.
    ///
    /// # Errors
    /// The system does not tell.
    fn is_on(&self) -> Result<bool, String>;

    /// Switches it.
    ///
    /// # Errors
    /// Why the system refused, for the user.
    fn turn(&self, on: bool) -> Result<(), String>;
}

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Around {
        context: Arc::clone(context),
        picker: FolderPicker::with_launcher(Titled, cfg!(windows)),
    })
}

struct Around {
    context: Arc<Context>,
    picker: FolderPicker<Titled>,
}

/// The Board's folder dialog under this app's name.
struct Titled;

impl DialogLauncher for Titled {
    fn launch(&self, program: &'static str) -> BoxFuture<DialogRun> {
        Box::pin(run_dialog(titled(program), PICK_TIMEOUT))
    }
}

fn titled(program: &str) -> Command {
    let mut command = dialog_command(program);
    command.env(TITLE_ENV, TITLE);
    command
}

/// What the dialog gave; closing it without a choice is an answer too.
fn picked(result: Result<String, PickError>) -> Result<Picked, String> {
    match result {
        Ok(folder) => Ok(Picked {
            folder: Some(folder).filter(|folder| !folder.is_empty()),
        }),
        Err(PickError::Unsupported) => Err(NO_DIALOG.to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

impl Around {
    async fn state(&self) -> Desktop {
        let is_on = self.with_start(|start| start.is_on()).await;
        Desktop {
            can_pick_folder: cfg!(windows),
            starts_with_system: is_on.ok(),
        }
    }

    /// The system's settings may be slow to answer.
    async fn with_start<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&dyn StartWithSystem) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let start = self.context.config.start_with_system.clone();
        let start = start.ok_or(NOT_HERE)?;
        let asked = tokio::task::spawn_blocking(move || ask(start.as_ref())).await;
        asked.map_err(|error| error.to_string())?
    }

    async fn save_image(&self, request: &Request) -> Result<SavedImage, String> {
        let wanted: SaveImage = request.params()?;
        let bytes = request.upload.as_deref().ok_or(UNKNOWN_COMMAND)?;
        let extension = extension(&wanted.mime).ok_or(BAD_TYPE)?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(TOO_LARGE.to_owned());
        }
        let home = &self.context.config.home;
        let folder = home.join(SERVER_JSON_DIR).join(IMAGE_FOLDER);
        let saved = save(&folder, extension, bytes).await;
        let path = saved.map_err(|_| NOT_SAVED.to_owned())?;
        remove_old(&folder).await;
        Ok(SavedImage { path })
    }
}

impl Feature for Around {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "desktop.state" => data(self.state().await),
                "desktop.pickFolder" => data(picked(self.picker.pick().await)?),
                "desktop.startWithSystem" => {
                    let Turn { on } = request.params()?;
                    self.with_start(move |start| start.turn(on)).await?;
                    Ok(Value::Null)
                }
                "desktop.saveImage" => data(self.save_image(&request).await?),
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }
}

fn extension(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// Keeps an image under a name of its own; the page never names a file.
async fn save(folder: &Path, extension: &str, bytes: &[u8]) -> std::io::Result<String> {
    tokio::fs::create_dir_all(folder).await?;
    let file = folder.join(format!("{IMAGE_PREFIX}{}.{extension}", random_uuid()?));
    tokio::fs::write(&file, bytes).await?;
    Ok(file.to_string_lossy().into_owned())
}

/// Removes this app's images after a week. One that stays harms nobody.
async fn remove_old(folder: &Path) {
    let Ok(mut entries) = tokio::fs::read_dir(folder).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(IMAGE_PREFIX) {
            continue;
        }
        let saved = entry.metadata().await.and_then(|meta| meta.modified());
        let age = saved.map(|at| SystemTime::now().duration_since(at).unwrap_or_default());
        if age.is_ok_and(|age| age > KEEP_IMAGES) {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_names_orchestra() {
        let command = titled("pwsh");
        let command = command.as_std();
        let title = command.get_envs().find(|(name, _)| *name == TITLE_ENV);
        assert_eq!(title.unwrap().1.unwrap(), TITLE);
        // The script still reads its title there.
        let reads = format!("$env:{TITLE_ENV}");
        assert!(
            command
                .get_args()
                .any(|arg| arg.to_string_lossy().contains(&reads))
        );
    }

    #[test]
    fn a_dialog_closed_without_a_choice_is_no_folder() {
        assert_eq!(picked(Ok(String::new())), Ok(Picked { folder: None }));
        let folder = Some("C:/work".to_owned());
        assert_eq!(picked(Ok("C:/work".to_owned())), Ok(Picked { folder }));
        assert_eq!(
            picked(Err(PickError::Unsupported)),
            Err(NO_DIALOG.to_owned())
        );
    }
}
