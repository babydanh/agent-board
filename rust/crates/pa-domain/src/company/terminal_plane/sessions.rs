//! [`TerminalSessions`]: company session runs to PTYs it owns (Node `terminalSessions.ts`).

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pa_protocol::messages::{TerminalClosedMessage, TerminalDataMessage};

use super::{
    TerminalHandle, TerminalMirror, TerminalSize, TerminalSpawner, exit_code_text, invalid_lease,
};
use crate::company::engine::IdSource;
use crate::company::state::CompanyError;

/// One session run's PTY, its controller lease, its frame counter and the size viewers were told.
struct Binding<M> {
    pty_id: String,
    lease_id: String,
    seq: i64,
    size: TerminalSize,
    mirror: M,
}

impl<M> Binding<M> {
    fn handle(&self) -> TerminalHandle {
        TerminalHandle {
            lease_id: self.lease_id.clone(),
            cols: self.size.cols,
            rows: self.size.rows,
            replay: None,
        }
    }
}

/// One PTY per (session, run epoch), spawned at the first attach. A re-attach (a second viewer,
/// or the same one after a reconnect) never spawns again: it issues a new controller lease. A
/// stale epoch can never write into the PTY of a newer one.
pub struct TerminalSessions<P, M> {
    pty: P,
    bindings: BTreeMap<(String, i64), Binding<M>>,
}

impl<P: TerminalSpawner, M: TerminalMirror> TerminalSessions<P, M> {
    /// No session bound yet.
    #[must_use]
    pub fn new(pty: P) -> Self {
        Self {
            pty,
            bindings: BTreeMap::new(),
        }
    }

    /// Spawns the run's PTY at the first attach; afterwards only moves the controller lease.
    ///
    /// # Errors
    /// The spawner's failure; nothing is bound then.
    pub fn attach(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        cols: Option<u16>,
        rows: Option<u16>,
        ids: &mut impl IdSource,
    ) -> Result<TerminalHandle, CompanyError> {
        let key = (session_id.to_owned(), run_epoch);
        if let Some(existing) = self.bindings.get_mut(&key) {
            existing.lease_id = ids.next_id();
            existing.size = TerminalSize {
                cols: cols.unwrap_or(existing.size.cols),
                rows: rows.unwrap_or(existing.size.rows),
            };
            return Ok(existing.handle());
        }
        let pty_id = ids.next_id();
        let spawned = self.pty.spawn(session_id, run_epoch, &pty_id)?;
        let binding = Binding {
            pty_id,
            lease_id: ids.next_id(),
            seq: 0,
            size: TerminalSize {
                cols: cols.unwrap_or(spawned.cols),
                rows: rows.unwrap_or(spawned.rows),
            },
            mirror: M::new(spawned.cols, spawned.rows),
        };
        let handle = binding.handle();
        self.bindings.insert(key, binding);
        Ok(handle)
    }

    /// Types the controller's input into the run's PTY.
    ///
    /// # Errors
    /// `stale_terminal_epoch`, `invalid_terminal_lease`, or the PTY's failure.
    pub fn write(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        data: &str,
        lease_id: &str,
    ) -> Result<(), CompanyError> {
        let binding = require(&mut self.bindings, session_id, run_epoch)?;
        assert_controller(binding, lease_id)?;
        self.pty.write(&binding.pty_id, data)
    }

    /// Resizes the run's PTY and mirror for the controller.
    ///
    /// # Errors
    /// `stale_terminal_epoch`, `invalid_terminal_lease`, or the PTY's failure.
    pub fn resize(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        cols: u16,
        rows: u16,
        lease_id: &str,
    ) -> Result<(), CompanyError> {
        let binding = require(&mut self.bindings, session_id, run_epoch)?;
        assert_controller(binding, lease_id)?;
        self.pty.resize(&binding.pty_id, cols, rows)?;
        binding.mirror.resize(cols, rows);
        binding.size = TerminalSize { cols, rows };
        Ok(())
    }

    /// Unbinds the run and kills its PTY.
    ///
    /// # Errors
    /// `stale_terminal_epoch`, `invalid_terminal_lease`, or the kill's failure (the run is
    /// unbound by then).
    pub fn detach(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        lease_id: &str,
    ) -> Result<(), CompanyError> {
        let binding = require(&mut self.bindings, session_id, run_epoch)?;
        assert_controller(binding, lease_id)?;
        let pty_id = binding.pty_id.clone();
        self.bindings.remove(&(session_id.to_owned(), run_epoch));
        self.pty.kill(&pty_id)
    }

    /// The run's serialized framebuffer (base64), for a fresh attach or a reconnect.
    ///
    /// # Errors
    /// `stale_terminal_epoch` when the run is not bound.
    pub fn snapshot(&mut self, session_id: &str, run_epoch: i64) -> Result<String, CompanyError> {
        let binding = require(&mut self.bindings, session_id, run_epoch)?;
        Ok(STANDARD.encode(binding.mirror.snapshot()))
    }

    /// Unbinds every run and kills its PTY, stopping at the first kill that fails.
    ///
    /// # Errors
    /// The first kill's failure; the runs not reached stay bound.
    pub fn dispose(&mut self) -> Result<(), CompanyError> {
        while let Some((_, binding)) = self.bindings.pop_first() {
            self.pty.kill(&binding.pty_id)?;
        }
        Ok(())
    }

    /// How many runs have a PTY.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.bindings.len()
    }

    /// Feeds a PTY's output to its run's mirror and stamps it as the run's next frame; `None` for
    /// a PTY no run owns.
    pub fn output(&mut self, pty_id: &str, bytes: &[u8]) -> Option<TerminalDataMessage> {
        let ((session_id, run_epoch), binding) = self
            .bindings
            .iter_mut()
            .find(|(_, binding)| !pty_id.is_empty() && binding.pty_id == pty_id)?;
        binding.mirror.feed(bytes);
        binding.seq += 1;
        Some(TerminalDataMessage {
            session_id: session_id.clone(),
            run_epoch: *run_epoch,
            seq: binding.seq,
            data: STANDARD.encode(bytes),
        })
    }

    /// Unbinds the run whose PTY exited and stamps its `terminalClosed` frame; `None` for a PTY no
    /// run owns.
    pub fn exited(
        &mut self,
        pty_id: &str,
        exit_code: Option<i64>,
    ) -> Option<TerminalClosedMessage> {
        let key = self
            .bindings
            .iter()
            .find(|(_, binding)| !pty_id.is_empty() && binding.pty_id == pty_id)
            .map(|(key, _)| key.clone())?;
        let binding = self.bindings.remove(&key)?;
        let (session_id, run_epoch) = key;
        Some(TerminalClosedMessage {
            session_id,
            run_epoch,
            seq: binding.seq + 1,
            reason: format!("process exited with code {}", exit_code_text(exit_code)),
        })
    }
}

/// The bound run, or `stale_terminal_epoch`: a mismatched epoch is a real condition (a restart
/// happened), not a typo, so the message names the epoch the session is at.
fn require<'a, M>(
    bindings: &'a mut BTreeMap<(String, i64), Binding<M>>,
    session_id: &str,
    run_epoch: i64,
) -> Result<&'a mut Binding<M>, CompanyError> {
    let key = (session_id.to_owned(), run_epoch);
    if !bindings.contains_key(&key) {
        let current = bindings
            .keys()
            .find(|(bound, _)| bound == session_id)
            .map(|(_, epoch)| *epoch);
        return Err(stale_epoch(session_id, run_epoch, current));
    }
    bindings
        .get_mut(&key)
        .ok_or_else(|| stale_epoch(session_id, run_epoch, None))
}

fn stale_epoch(session_id: &str, run_epoch: i64, current: Option<i64>) -> CompanyError {
    let message = match current {
        Some(current) => format!("Session {session_id} is at epoch {current}, not {run_epoch}."),
        None => format!("No terminal attached for session {session_id}."),
    };
    CompanyError::new("stale_terminal_epoch", message)
}

/// Refuses a lease that is not the run's current controller.
fn assert_controller<M>(binding: &Binding<M>, lease_id: &str) -> Result<(), CompanyError> {
    if binding.lease_id == lease_id {
        Ok(())
    } else {
        Err(invalid_lease())
    }
}
