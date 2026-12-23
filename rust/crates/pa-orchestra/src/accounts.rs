//! F4: the accounts a conductor can use. Claude Code keeps one sign-in per config folder, so an
//! account is a name and such a folder, listed by the user in `orchestra-accounts.json` beside
//! `orchestra.json`. Nothing inside a folder is ever opened.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::contract::accounts::{Account, AccountState};
use crate::wire::Engine;

pub(crate) const FILE: &str = "orchestra-accounts.json";
/// The one the program is signed in with.
const STANDARD: &str = "standard";
const STANDARD_NAME: &str = "Đang đăng nhập";
const MAX_LISTED: usize = 20;

/// A chosen account; its id is its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    /// What the user calls it.
    pub name: String,
    /// The config folder.
    pub dir: String,
}

/// What the file lists; nothing when it is missing or not the expected JSON.
fn listed(file: &Path) -> Vec<Chosen> {
    let bytes = fs::read(file).unwrap_or_default();
    let mut all: Vec<Chosen> = serde_json::from_slice(&bytes).unwrap_or_default();
    all.retain(|a| !a.name.is_empty() && a.name != STANDARD && Path::new(&a.dir).is_absolute());
    all.truncate(MAX_LISTED);
    all
}

pub(crate) fn all(file: &Path, engine: Engine) -> Vec<Account> {
    let account = |id: &str, name: &str, state, standard| Account {
        id: id.to_owned(),
        name: name.to_owned(),
        engine,
        state,
        standard,
    };
    let standard = account(STANDARD, STANDARD_NAME, AccountState::Unknown, true);
    let mut all = vec![standard];
    // Only Claude Code takes another config folder.
    if engine == Engine::Claude {
        all.extend(listed(file).iter().map(|one| {
            let there = Path::new(&one.dir).is_dir();
            let state = if there {
                AccountState::Unknown
            } else {
                AccountState::SignedOut
            };
            account(&one.name, &one.name, state, false)
        }));
    }
    all
}

/// The account of an id; `None` in the answer is the standard one.
pub(crate) fn chosen(
    file: &Path,
    engine: Engine,
    id: Option<&str>,
) -> Result<Option<Chosen>, &'static str> {
    const UNKNOWN: &str = "Không thấy tài khoản này";
    match id {
        None | Some(STANDARD) => Ok(None),
        Some(_) if engine != Engine::Claude => Err(UNKNOWN),
        Some(id) => {
            let found = listed(file).into_iter().find(|one| one.name == id);
            found.map(Some).ok_or(UNKNOWN)
        }
    }
}
