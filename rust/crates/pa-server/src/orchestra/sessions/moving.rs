//! Claude Code sessions open in terminals outside the app, and moving one in: its program there is
//! ended first, for two programs writing one session file damage it.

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
    /// Those with a conversation, each with its process.
    async fn opened(&self) -> Result<Vec<(u32, OpenState, Listed)>, String> {
        let (records, table) = quiet::open(&self.context).await?;
        let mut listed = self.all().await?;
        let running = quiet::running(&records, &table, now_ms());
        let one = |(record, _, command): (&claude::Record, u64, bool)| {
            let id = &record.session_id;
            let at = listed.iter().position(|l| &l.session.session_id == id)?;
            let state = state_of(&record.status, command);
            Some((record.pid, state, listed.swap_remove(at)))
        };
        Ok(running.into_iter().filter_map(one).collect())
    }

    pub(super) async fn list_open(&self) -> Answer {
        let shown = |(_, state, listed): (u32, OpenState, Listed)| {
            let session = listed.session;
            let blank = self.context.service.blank_in(&session.folder);
            OpenSession {
                into: blank.map(|(_, name)| name),
                session_id: session.session_id,
                title: session.title,
                folder: session.folder,
                state,
            }
        };
        let items = self.opened().await?.into_iter().map(shown).collect();
        data(OpenSessions { items })
    }

    /// Looks again at the press: one that started working meanwhile is left alone.
    pub(super) async fn move_in(&self, wanted: Move) -> Answer {
        let found = self.opened().await?.into_iter();
        let mut found = found.filter(|(.., l)| l.session.session_id == wanted.session_id);
        let (pid, state, listed) = found.next().ok_or(GONE)?;
        if let Some(reason) = stays(state, wanted.stop_command) {
            return Err(reason.to_owned());
        }
        let Place::Claude(path) = listed.at else {
            return Err(ONLY_CLAUDE.to_owned());
        };
        if !quiet::end(pid, MOVED).await {
            return Err(REFUSED.to_owned());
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
