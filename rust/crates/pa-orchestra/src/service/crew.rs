//! The workers of the projects as a clean-up sees them, and the removal of one that is done.

use std::sync::Arc;

use super::{Service, State, beside, lock};
use crate::conductor::Conductor;

const NEW: &str = "Chưa làm việc nào";
const AT_WORK: &str = "Đang làm hoặc còn việc chờ";
const ASKS: &str = "Đang chờ bạn trả lời";
const FAILED: &str = "Lượt cuối bị lỗi";
const SHOWN: &str = "Đang mở cmd";

/// A worker, and why it is not done yet.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it")]
pub struct Member {
    pub id: String,
    pub name: String,
    /// Where it works; its own copy may not be made yet or be gone again.
    pub folder: String,
    /// The repository its own copy is of, and its branch there.
    pub copy: Option<(String, String)>,
    pub busy: Option<&'static str>,
}

/// Why the worker is not done, if it is not.
fn busy(state: &State, one: &Conductor) -> Option<&'static str> {
    let view = one.view();
    if one.work_files().is_some() || beside::awaited(state, one.id()) {
        Some(AT_WORK)
    } else if one.has_on_desk() {
        Some(ASKS)
    } else if one.failed() {
        Some(FAILED)
    } else if view.screen {
        Some(SHOWN)
    } else {
        view.chat.is_empty().then_some(NEW)
    }
}

impl Service {
    /// The workers of `project`, or of all.
    #[must_use]
    pub fn crew(&self, project: Option<&str>) -> Vec<Member> {
        let state = lock(&self.state);
        let workers = state.conductors.iter().filter(|c| c.is_worker());
        let wanted = workers.filter(|c| project.is_none() || c.parent() == project);
        let member = |one: &Conductor| Member {
            id: one.id().to_owned(),
            name: one.name().to_owned(),
            folder: one.folder().to_owned(),
            copy: one
                .worktree()
                .map(|tree| (tree.repository.clone(), tree.branch.clone())),
            busy: busy(&state, one),
        };
        wanted.map(member).collect()
    }

    /// Removes a worker unless it got something to do meanwhile. Its files and branch stay.
    ///
    /// # Errors
    /// It is not done, or not there any more.
    pub fn let_go(self: &Arc<Self>, id: &str) -> Result<(), String> {
        self.remove_if(id, |state| {
            let one = state.conductors.iter().find(|c| c.id() == id);
            one.is_some_and(|one| one.is_worker() && busy(state, one).is_none())
        })
    }
}
