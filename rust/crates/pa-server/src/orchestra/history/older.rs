//! F7: the Claude Code sessions of the conductors' projects, where the conversation the page has
//! let go of still is.

use std::path::{Path, PathBuf};

use pa_orchestra::contract::history::{Hit, HitKind};
use pa_orchestra::wire::Orchestra;

use super::search::snippet;
use crate::orchestra::sessions::claude::{self, Home};

/// Newest sessions of those projects that are searched.
const MAX_SESSIONS: usize = 40;

/// A session of a conductor's project, with that conductor's id.
struct Ours {
    conductor: String,
    session: claude::Session,
}

fn ours(homes: &[Home], orchestras: &[Orchestra]) -> Vec<Ours> {
    let folder = |text: &str| Path::new(text).canonicalize().ok();
    let projects: Vec<(&str, PathBuf)> = orchestras
        .iter()
        .filter_map(|o| Some((o.id.as_str(), folder(&o.folder)?)))
        .collect();
    let conductor_of = |session: &claude::Session| {
        let at = folder(&session.folder)?;
        let (id, _) = projects.iter().find(|(_, project)| *project == at)?;
        Some((*id).to_owned())
    };
    claude::sessions(homes)
        .into_iter()
        .filter_map(|session| {
            Some(Ours {
                conductor: conductor_of(&session)?,
                session,
            })
        })
        .take(MAX_SESSIONS)
        .collect()
}

/// One hit per session that holds `needle`: its newest line that does.
pub(super) fn search(homes: &[Home], orchestras: &[Orchestra], needle: &str) -> Vec<Hit> {
    ours(homes, orchestras)
        .into_iter()
        .filter_map(|found| {
            let lines = claude::conversation(&found.session.file.path);
            let (at, snippet) = lines
                .iter()
                .rev()
                .find_map(|line| Some((line.at, snippet(&line.text, needle)?)))?;
            Some(Hit {
                hit_id: Some(format!("s:{}", found.session.id)),
                kind: HitKind::Session,
                title: found.session.title,
                snippet,
                at,
                id: Some(found.conductor),
                job_id: None,
            })
        })
        .collect()
}

/// The file of a session that a search could have named.
pub(super) fn file(homes: &[Home], orchestras: &[Orchestra], id: &str) -> Option<PathBuf> {
    let found = ours(homes, orchestras);
    let found = found.into_iter().find(|found| found.session.id == id)?;
    Some(found.session.file.path)
}
