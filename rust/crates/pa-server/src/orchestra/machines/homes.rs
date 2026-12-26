//! Where each worker last ran on another machine: the machine, the task's name (which is its
//! path there) and the session, so that the next work goes back to all three.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Home {
    pub(super) machine: String,
    pub(super) slug: String,
    pub(super) session: String,
    pub(super) repo: String,
    /// The branch its work was sent back on.
    pub(super) back: String,
}

/// By the worker's conductor.
pub(super) struct Homes {
    file: PathBuf,
    all: Mutex<BTreeMap<String, Home>>,
}

impl Homes {
    pub(super) fn new(file: PathBuf) -> Self {
        // Unread, a worker only starts a new session from its notebook.
        let text = std::fs::read(&file).ok();
        let all = text.and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            all: Mutex::new(all.unwrap_or_default()),
        }
    }

    pub(super) fn of(&self, worker: &str) -> Option<Home> {
        let all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(worker).cloned()
    }

    pub(super) fn keep(&self, worker: &str, home: Home) {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        if all.get(worker) == Some(&home) {
            return;
        }
        all.insert(worker.to_owned(), home);
        let next = self.file.with_extension("json.tmp");
        let written = serde_json::to_vec(&*all).ok().and_then(|text| {
            std::fs::write(&next, text).ok()?;
            std::fs::rename(&next, &self.file).ok()
        });
        if written.is_none() {
            eprintln!("[Orchestra] the places of the workers were not saved");
        }
    }
}
