//! Sessions of terminals outside the app that go on as the talk of a conductor.

use std::path::Path;
use std::sync::Arc;

use super::{
    CLOSING, MAX_CONDUCTORS, MAX_NAME_CHARS, Service, State, TOO_MANY, free_look, lock, next_id,
    real_folder, tree,
};
use crate::accounts::Chosen;
use crate::conductor::Conductor;
use crate::wire::ChatBody;

/// A session to go on with. Its program has ended.
#[derive(Debug)]
pub struct Moved {
    /// Its id. The caller makes sure that it is one.
    pub session: String,
    /// Where it ran.
    pub folder: String,
    /// Whose config folder it is in; `None` is the standard one.
    pub account: Option<Chosen>,
    /// What was said in it, with when.
    pub said: Vec<(i64, ChatBody)>,
}

impl Service {
    /// The id and name of the project's conductor in `folder` nothing was ever said to.
    #[must_use]
    pub fn blank_in(&self, folder: &str) -> Option<(String, String)> {
        let folder = real_folder(folder).ok()?;
        let state = lock(&self.state);
        let mut projects = state.conductors.iter().filter(|c| tree::is_project(c));
        let blank = projects.find(|c| c.folder() == folder && c.is_blank())?;
        Some((blank.id().to_owned(), blank.name().to_owned()))
    }

    /// Whether [`Service::move_in`] would take a session of `folder`: asked before its program
    /// elsewhere is ended. May block.
    ///
    /// # Errors
    /// As for `move_in`: the folder is gone, there are too many conductors, or the app closes.
    pub fn room_for(&self, folder: &str) -> Result<(), String> {
        if self.blank_in(folder).is_some() {
            return Ok(());
        }
        real_folder(folder)?;
        has_room(&lock(&self.state))
    }

    /// Goes on here with a session whose program elsewhere the caller has ended: in the blank
    /// conductor of its folder, else in one of its own beside those of that folder. Its id.
    ///
    /// # Errors
    /// The folder is gone, there are too many conductors, or the app closes.
    pub async fn move_in(self: &Arc<Self>, moved: Moved) -> Result<String, String> {
        if let Some((id, _)) = self.blank_in(&moved.folder) {
            self.with(&id, |conductor, _| conductor.move_in(moved))?;
            return Ok(id);
        }
        let wanted = moved.folder.clone();
        let found = tokio::task::spawn_blocking(move || {
            let folder = real_folder(&wanted)?;
            let apps = crate::git::apps_below(Path::new(&folder));
            Ok::<_, String>((folder, apps))
        });
        let (folder, apps) = found.await.map_err(|error| error.to_string())??;
        let mut state = lock(&self.state);
        has_room(&state)?;
        let name = free_name(&state, &folder);
        let look = free_look(&state);
        let id = next_id(&mut state);
        let mut conductor = Conductor::new(&id, &name, &folder, look);
        conductor.move_in(moved)?;
        conductor.set_apps(apps);
        self.add(state, conductor);
        Ok(id)
    }
}

/// Whether one more project may begin.
fn has_room(state: &State) -> Result<(), String> {
    if state.closed {
        return Err(CLOSING.to_owned());
    }
    let projects = state.conductors.iter().filter(|c| tree::is_project(c));
    if projects.count() >= MAX_CONDUCTORS as usize {
        return Err(TOO_MANY.to_owned());
    }
    Ok(())
}

/// The name of the folder's first conductor, else of the folder, with a number when it is taken.
fn free_name(state: &State, folder: &str) -> String {
    let projects = state.conductors.iter().filter(|c| tree::is_project(c));
    let mut same = projects.filter(|c| c.folder() == folder);
    let last = folder.rsplit('/').next().unwrap_or(folder);
    let base = same.next().map_or(last, Conductor::name);
    let taken = |name: &str| state.conductors.iter().any(|c| c.name() == name);
    let numbered = |n: u32| {
        let end = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let room = MAX_NAME_CHARS.saturating_sub(end.len());
        let start: String = base.chars().take(room).collect();
        format!("{}{end}", start.trim_end())
    };
    // There are fewer conductors than numbers.
    (1..=u32::MAX)
        .map(numbered)
        .find(|name| !taken(name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::service::Config;

    #[tokio::test]
    async fn a_folder_that_is_gone_is_refused_before_anything_is_ended() {
        let id = pa_os::system::random_uuid().unwrap();
        let home = std::env::temp_dir().join(format!("pa-room-{id}"));
        std::fs::create_dir_all(&home).unwrap();
        let service = Service::start(Config {
            file: home.join("orchestra.json"),
            claude: "no-such-program".into(),
            extra_args: Vec::new(),
            idle: std::time::Duration::from_mins(1),
            omp: None,
            sessions: None,
        })
        .await
        .unwrap();
        assert_eq!(service.room_for(home.to_str().unwrap()), Ok(()));
        let gone = home.join("gone");
        assert!(service.room_for(gone.to_str().unwrap()).is_err());
        service.shutdown().await;
        std::fs::remove_dir_all(home).unwrap();
    }
}
