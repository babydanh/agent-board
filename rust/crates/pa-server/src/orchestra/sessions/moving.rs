//! Claude Code sessions open in terminals outside the app, and moving one in: its program there is
//! ended first, for two programs writing one session file damage it.

use std::path::Path;
use std::sync::Arc;

use pa_orchestra::contract::sessions::{Move, OpenSession, OpenSessions, OpenState, Taken};
use pa_orchestra::contract::{PastKind, PastLine};
use pa_orchestra::service::Moved;
use pa_orchestra::wire::ChatBody;

use super::{Answer, GONE, Listed, ONLY_CLAUDE, Place, Sessions, blocking, claude, data};
use crate::orchestra::cleanup::{now_ms, quiet};

/// What was said last, shown until its terminal is opened.
const SAID: usize = 20;

const BUSY: &str = "Cmd này đang làm, chờ nó xong lượt";
const ASKS: &str = "Cmd này đang chờ bạn trả lời";
const COMMAND: &str = "Còn lệnh đang chạy trong cmd này";
const UNKNOWN: &str = "Chưa rõ cmd này đang làm gì";
const MOVED: &str = "Phiên này đã chuyển vào Orchestra. Đóng khung này được rồi.";
const REFUSED: &str = "Không đóng được cmd này";
const UNREADABLE: &str = "Không đọc được tệp của phiên này";

/// A session and every terminal that has it open.
struct Opened {
    at: Vec<(u32, OpenState)>,
    listed: Listed,
}

pub(super) fn state_of(status: &str, command: bool) -> OpenState {
    match status {
        "busy" => OpenState::Busy,
        "waiting" => OpenState::Asks,
        "idle" if command => OpenState::Command,
        "idle" => OpenState::Idle,
        _ => OpenState::Unknown,
    }
}

/// Why it stays where it is.
pub(super) fn stays(state: OpenState, stop_command: bool) -> Option<&'static str> {
    match state {
        OpenState::Idle => None,
        OpenState::Command if stop_command => None,
        OpenState::Command => Some(COMMAND),
        OpenState::Busy => Some(BUSY),
        OpenState::Asks => Some(ASKS),
        OpenState::Unknown => Some(UNKNOWN),
    }
}

/// The state shown for all its terminals: one that keeps it where it is goes first.
fn shown_state(at: &[(u32, OpenState)]) -> OpenState {
    let rank = |state: &OpenState| {
        (
            stays(*state, true).is_some(),
            stays(*state, false).is_some(),
        )
    };
    let states = at.iter().map(|&(_, state)| state);
    states.max_by_key(rank).unwrap_or(OpenState::Unknown)
}

/// Why a session stays: one of its terminals is not at rest.
fn refusal(at: &[(u32, OpenState)], stop_command: bool) -> Option<String> {
    let reason = at
        .iter()
        .find_map(|&(_, state)| stays(state, stop_command))?;
    Some(match at.len() {
        1 => reason.to_owned(),
        n => format!("Phiên này đang mở ở {n} cmd, có cmd chưa nghỉ. {reason}"),
    })
}

/// The last words of both sides.
pub(super) fn said(lines: Vec<PastLine>) -> Vec<(i64, ChatBody)> {
    let body = |line: PastLine| {
        let text = line.text;
        let body = match line.kind {
            PastKind::User => ChatBody::User { text },
            PastKind::Text => ChatBody::Text { text },
            PastKind::Tool | PastKind::Result => return None,
        };
        Some((line.at.unwrap_or_default(), body))
    };
    let mut all: Vec<_> = lines.into_iter().filter_map(body).collect();
    all.split_off(all.len().saturating_sub(SAID))
}

impl Sessions {
    /// Those with a conversation, each with its processes.
    async fn opened(&self) -> Result<Vec<Opened>, String> {
        let (records, table) = quiet::open(&self.context).await?;
        let mut listed = self.all().await?;
        let mut found: Vec<Opened> = Vec::new();
        for (record, _, command) in quiet::running(&records, &table, now_ms()) {
            let id = &record.session_id;
            let at = (record.pid, state_of(&record.status, command));
            if let Some(one) = found
                .iter_mut()
                .find(|o| &o.listed.session.session_id == id)
            {
                // Account folders that are one on disk hold the same record twice.
                if !one.at.iter().any(|&(pid, _)| pid == record.pid) {
                    one.at.push(at);
                }
            } else if let Some(n) = listed.iter().position(|l| &l.session.session_id == id) {
                let listed = listed.swap_remove(n);
                found.push(Opened {
                    at: vec![at],
                    listed,
                });
            }
        }
        Ok(found)
    }

    pub(super) async fn list_open(&self) -> Answer {
        let shown = |Opened { at, listed }: Opened| {
            let session = listed.session;
            let blank = self.context.service.blank_in(&session.folder);
            OpenSession {
                into: blank.map(|(_, name)| name),
                session_id: session.session_id,
                title: session.title,
                folder: session.folder,
                state: shown_state(&at),
            }
        };
        let items = self.opened().await?.into_iter().map(shown).collect();
        data(OpenSessions { items })
    }

    /// Asked before anything is ended: a session the app cannot take stays in its terminal.
    async fn takeable(&self, path: &Path, folder: &str) -> Result<(), String> {
        let service = Arc::clone(&self.context.service);
        let (path, folder) = (path.to_path_buf(), folder.to_owned());
        blocking(move || {
            std::fs::File::open(&path).map_err(|_| UNREADABLE.to_owned())?;
            service.room_for(&folder)
        })
        .await?
    }

    /// Looks again at the press: one that started working meanwhile is left alone.
    pub(super) async fn move_in(&self, wanted: Move) -> Answer {
        let mut found = self.opened().await?.into_iter();
        let found = found.find(|o| o.listed.session.session_id == wanted.session_id);
        let Opened { at, listed } = found.ok_or(GONE)?;
        if let Some(reason) = refusal(&at, wanted.stop_command) {
            return Err(reason);
        }
        let Place::Claude(path) = listed.at else {
            return Err(ONLY_CLAUDE.to_owned());
        };
        self.takeable(&path, &listed.session.folder).await?;
        // Every one: a terminal left open would write the same session file.
        for (pid, _) in at {
            if !quiet::end(pid, MOVED).await {
                return Err(REFUSED.to_owned());
            }
        }
        let lines = blocking(move || claude::conversation(&path)).await?;
        let moved = Moved {
            session: listed.session.session_id,
            folder: listed.session.folder,
            account: listed.account,
            said: said(lines),
        };
        let id = self.context.service.move_in(moved).await?;
        data(Taken { id })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// TC-MOVE-02: only one at rest is moved; a command it started is stopped only when told so.
    #[test]
    fn only_a_session_at_rest_is_moved() {
        let moves = |status: &str, command, stop| stays(state_of(status, command), stop).is_none();
        assert!(moves("idle", false, false));
        assert!(!moves("idle", true, false) && moves("idle", true, true));
        for status in ["busy", "waiting", ""] {
            assert!(!moves(status, true, true), "{status}");
        }
    }

    #[test]
    fn a_session_in_two_terminals_moves_only_when_both_rest() {
        let both = [(1, OpenState::Idle), (2, OpenState::Busy)];
        let why = refusal(&both, true).unwrap();
        assert!(why.contains("2 cmd") && why.ends_with(BUSY), "{why}");
        assert_eq!(shown_state(&both), OpenState::Busy);
        assert_eq!(
            refusal(&[(1, OpenState::Idle), (2, OpenState::Idle)], false),
            None
        );
    }

    #[test]
    fn the_last_words_of_both_sides_are_kept() {
        let line = |kind, n: i64| PastLine {
            at: Some(n),
            kind,
            text: n.to_string(),
        };
        let mut lines: Vec<_> = (0..30).map(|n| line(PastKind::User, n)).collect();
        lines.push(line(PastKind::Tool, 30));
        lines.push(line(PastKind::Text, 31));
        let kept = said(lines);
        assert_eq!((kept.len(), kept[0].0), (SAID, 11));
        assert_eq!(
            kept[19].1,
            ChatBody::Text {
                text: "31".to_owned()
            }
        );
    }
}
