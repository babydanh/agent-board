//! [`RunnerTerminalGateway`]: terminal control bound to the PTY a company run already owns (Node
//! `companyTerminalGateway.ts`), plus the output and exit frames the runtime stamps for that run.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pa_protocol::messages::{TerminalClosedMessage, TerminalDataMessage, TerminalSnapshotMessage};

use super::{
    TERMINAL_INPUT_MAX_BYTES, TerminalHandle, TerminalMirror, TerminalPty, TerminalSize,
    bound_framebuffer, exit_code_text, invalid_lease, runner_pty_session_id,
};
use crate::company::engine::IdSource;
use crate::company::state::CompanyError;

/// One live run's terminal: its size, its mirror, its frame counter and its controller lease.
struct RunTerminal<M> {
    run_epoch: i64,
    size: TerminalSize,
    mirror: M,
    seq: i64,
    lease: Option<String>,
}

/// The read-only view of a live run's screen a share link shows (Node `TerminalPeek`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeekScreen {
    /// Columns of the run's PTY.
    pub cols: u16,
    /// Rows of the run's PTY.
    pub rows: u16,
    /// The bounded screen as text (lossy UTF-8, as Node's `toString('utf8')`).
    pub text: String,
}

/// Viewer control of each live company run's PTY: attach (lease + replay), input, resize, detach,
/// and the seq of every frame the run's viewers receive. It never spawns and never signals the
/// process: a detached terminal is a closed window, not a cancelled run.
pub struct RunnerTerminalGateway<P, M> {
    pty: P,
    /// Live runs by session id: at most one live epoch per session.
    runs: BTreeMap<String, RunTerminal<M>>,
}

impl<P: TerminalPty, M: TerminalMirror> RunnerTerminalGateway<P, M> {
    /// A plane with no live run over the host's PTY port.
    #[must_use]
    pub fn new(pty: P) -> Self {
        Self {
            pty,
            runs: BTreeMap::new(),
        }
    }

    /// Registers the run the runtime just started, with a blank mirror of the PTY's start size. It
    /// replaces any earlier run of the session (a restart), lease and seq included.
    pub fn open_run(&mut self, session_id: &str, run_epoch: i64, size: TerminalSize) {
        let run = RunTerminal {
            run_epoch,
            size,
            mirror: M::new(size.cols, size.rows),
            seq: 0,
            lease: None,
        };
        self.runs.insert(session_id.to_owned(), run);
    }

    /// True only while this exact run is the session's live one.
    #[must_use]
    pub fn is_live(&self, session_id: &str, run_epoch: i64) -> bool {
        self.live_epoch(session_id) == Some(run_epoch)
    }

    /// The epoch of the session's live run, if it has one.
    #[must_use]
    pub fn live_epoch(&self, session_id: &str) -> Option<i64> {
        self.runs.get(session_id).map(|run| run.run_epoch)
    }

    /// Hands the run's terminal to a new viewer: resizes the shared PTY first when the asked size
    /// differs, reads the framebuffer and gives it the next seq in the same step (so every later
    /// frame is newer than the replay), then moves the controller lease to a fresh id.
    ///
    /// # Errors
    /// `terminal_session_not_live` for an epoch that is not the live one; a failed PTY resize.
    pub fn attach(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        cols: Option<u16>,
        rows: Option<u16>,
        ids: &mut impl IdSource,
    ) -> Result<TerminalHandle, CompanyError> {
        let run = live_run(&mut self.runs, session_id, run_epoch)?;
        let size = TerminalSize {
            cols: cols.unwrap_or(run.size.cols),
            rows: rows.unwrap_or(run.size.rows),
        };
        if size != run.size {
            // Resizing changes the shared PTY, so it happens before the new lease is issued.
            self.pty.resize(
                &runner_pty_session_id(session_id, run_epoch),
                size.cols,
                size.rows,
            )?;
            run.mirror.resize(size.cols, size.rows);
            run.size = size;
        }
        let screen = run.mirror.snapshot();
        run.seq += 1;
        let replay = TerminalSnapshotMessage {
            session_id: session_id.to_owned(),
            run_epoch,
            seq: run.seq,
            data: STANDARD.encode(bound_framebuffer(screen.as_bytes())),
        };
        let lease_id = ids.next_id();
        run.lease = Some(lease_id.clone());
        Ok(TerminalHandle {
            lease_id,
            cols: size.cols,
            rows: size.rows,
            replay: Some(replay),
        })
    }

    /// Forwards the controller's own keystrokes; nothing is buffered or replayed, so a reattaching
    /// viewer never re-sends input it did not type.
    ///
    /// # Errors
    /// `terminal_session_not_live`, `invalid_terminal_lease`, `terminal_input_too_large` (over
    /// [`TERMINAL_INPUT_MAX_BYTES`] UTF-8 bytes), or the PTY's failure.
    pub fn write(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        data: &str,
        lease_id: &str,
    ) -> Result<(), CompanyError> {
        let run = live_run(&mut self.runs, session_id, run_epoch)?;
        assert_controller(run, lease_id)?;
        if data.len() > TERMINAL_INPUT_MAX_BYTES {
            return Err(CompanyError::new(
                "terminal_input_too_large",
                format!("A terminal input chunk may not exceed {TERMINAL_INPUT_MAX_BYTES} bytes."),
            ));
        }
        self.pty
            .write(&runner_pty_session_id(session_id, run_epoch), data)
    }

    /// Resizes the run's PTY, then its mirror, for the current controller.
    ///
    /// # Errors
    /// `terminal_session_not_live`, `invalid_terminal_lease`, or the PTY's failure (the size is
    /// then left as it was).
    pub fn resize(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        cols: u16,
        rows: u16,
        lease_id: &str,
    ) -> Result<(), CompanyError> {
        let run = live_run(&mut self.runs, session_id, run_epoch)?;
        assert_controller(run, lease_id)?;
        self.pty
            .resize(&runner_pty_session_id(session_id, run_epoch), cols, rows)?;
        run.mirror.resize(cols, rows);
        run.size = TerminalSize { cols, rows };
        Ok(())
    }

    /// Releases the viewer; the runner keeps its process.
    ///
    /// # Errors
    /// `terminal_not_attached` when nobody holds this run's terminal; `invalid_terminal_lease`
    /// when someone else does.
    pub fn detach(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        lease_id: &str,
    ) -> Result<(), CompanyError> {
        let held = self
            .runs
            .get_mut(session_id)
            .filter(|run| run.run_epoch == run_epoch && run.lease.is_some());
        let Some(run) = held else {
            return Err(CompanyError::new(
                "terminal_not_attached",
                format!("No terminal is attached for {session_id}."),
            ));
        };
        assert_controller(run, lease_id)?;
        run.lease = None;
        Ok(())
    }

    /// The next frame seq of a live run; it never restarts while the run lives.
    pub fn next_seq(&mut self, session_id: &str, run_epoch: i64) -> Option<i64> {
        let run = live_run(&mut self.runs, session_id, run_epoch).ok()?;
        run.seq += 1;
        Some(run.seq)
    }

    /// Feeds the run's PTY output to its mirror and stamps it as the run's next `terminalData`
    /// frame (base64, exactly as the PTY produced it); `None` for a run that is not live.
    pub fn output(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        bytes: &[u8],
    ) -> Option<TerminalDataMessage> {
        let run = live_run(&mut self.runs, session_id, run_epoch).ok()?;
        run.mirror.feed(bytes);
        run.seq += 1;
        Some(TerminalDataMessage {
            session_id: session_id.to_owned(),
            run_epoch,
            seq: run.seq,
            data: STANDARD.encode(bytes),
        })
    }

    /// The `terminalClosed` frame for the exit of the run's process (Node `onPtyEvent`); `None`
    /// for a run that is not live. The run stays registered until [`Self::forget_run`].
    pub fn closed(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        exit_code: Option<i64>,
    ) -> Option<TerminalClosedMessage> {
        let run = live_run(&mut self.runs, session_id, run_epoch).ok()?;
        run.seq += 1;
        Some(TerminalClosedMessage {
            session_id: session_id.to_owned(),
            run_epoch,
            seq: run.seq,
            reason: format!(
                "the native process exited with code {}",
                exit_code_text(exit_code)
            ),
        })
    }

    /// A read-only view of the session's live run: its size and bounded screen as text. It takes
    /// no lease and cannot reach the process; `None` without a live run.
    pub fn peek(&mut self, session_id: &str) -> Option<PeekScreen> {
        let run = self.runs.get_mut(session_id)?;
        let screen = run.mirror.snapshot();
        Some(PeekScreen {
            cols: run.size.cols,
            rows: run.size.rows,
            text: String::from_utf8_lossy(bound_framebuffer(screen.as_bytes())).into_owned(),
        })
    }

    /// True when a viewer currently holds this run's terminal.
    #[must_use]
    pub fn has_viewer(&self, session_id: &str, run_epoch: i64) -> bool {
        self.runs
            .get(session_id)
            .is_some_and(|run| run.run_epoch == run_epoch && run.lease.is_some())
    }

    /// Forgets the run (its viewer, seq and mirror) when it ended; a newer run of the session is
    /// kept. Never signals the process.
    pub fn forget_run(&mut self, session_id: &str, run_epoch: i64) {
        if self.is_live(session_id, run_epoch) {
            self.runs.remove(session_id);
        }
    }
}

/// The run when `run_epoch` is the session's live one.
fn live_run<'a, M>(
    runs: &'a mut BTreeMap<String, RunTerminal<M>>,
    session_id: &str,
    run_epoch: i64,
) -> Result<&'a mut RunTerminal<M>, CompanyError> {
    match runs.get_mut(session_id) {
        Some(run) if run.run_epoch == run_epoch => Ok(run),
        _ => Err(CompanyError::new(
            "terminal_session_not_live",
            format!(
                "Session {session_id} has no live run at epoch {run_epoch}; its terminal is not available."
            ),
        )),
    }
}

/// Refuses a lease that is not the run's current controller.
fn assert_controller<M>(run: &RunTerminal<M>, lease_id: &str) -> Result<(), CompanyError> {
    if run.lease.as_deref() == Some(lease_id) {
        Ok(())
    } else {
        Err(invalid_lease())
    }
}
