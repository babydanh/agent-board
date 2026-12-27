//! A habit the user agreed to becomes a file of its project.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;

use super::{NO_CONDUCTOR, Service, lock};

const NO_HABIT: &str = "Không có nếp nào đang chờ";
const NO_PROJECT: &str = "Tổng không có dự án riêng: sửa nếp ở con của dự án";
const THERE: &str = "Đã có nếp tên này: cho thay thì gửi lại";
const NOT_KEPT: &str = "Không ghi được nếp vào dự án";

impl Service {
    /// The user corrects how one works: it answers with a habit that waits for their yes.
    ///
    /// # Errors
    /// There is no such conductor, or it stands in no project.
    pub fn ask_habit(self: &Arc<Self>, id: &str, words: &str) -> Result<(), String> {
        self.project_of(id)?;
        self.with(id, |conductor, now| conductor.ask_habit(words, now))
    }

    /// Writes the habit that waits, with the text as the user left it.
    ///
    /// # Errors
    /// None waits, one of its name is there already, or the file cannot be written.
    pub fn keep_habit(self: &Arc<Self>, id: &str, text: &str, replace: bool) -> Result<(), String> {
        let project = self.project_of(id)?;
        let habit = self.orchestra(id).and_then(|one| one.habit);
        let mut habit = habit.ok_or(NO_HABIT)?;
        if !text.trim().is_empty() {
            text.trim().clone_into(&mut habit.text);
        }
        habit
            .write(&project, replace)
            .map_err(|error| match error.kind() {
                ErrorKind::AlreadyExists => THERE,
                _ => NOT_KEPT,
            })?;
        // The next start of its program reads the file.
        self.with(id, |conductor, _| {
            conductor.drop_habit();
            Ok(conductor.restart_at_rest())
        })
    }

    /// The user does not want the habit.
    ///
    /// # Errors
    /// There is no such conductor.
    pub fn drop_habit(self: &Arc<Self>, id: &str) -> Result<(), String> {
        self.with(id, |conductor, _| {
            conductor.drop_habit();
            Ok(Vec::new())
        })
    }

    /// The project's own folder, also for a worker that stands in a copy of it.
    fn project_of(&self, id: &str) -> Result<PathBuf, String> {
        let mut state = lock(&self.state);
        let one = state.find(id).ok_or(NO_CONDUCTOR)?;
        if one.is_lead() {
            return Err(NO_PROJECT.to_owned());
        }
        let copy_of = one.worktree().map(|tree| tree.repository.as_str());
        Ok(copy_of.unwrap_or(one.folder()).into())
    }
}
