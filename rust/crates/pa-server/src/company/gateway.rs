//! `RunnerTerminalGateway` (`server/src/company/companyTerminalGateway.ts`): a viewer's control of
//! the PTY a run already started under `<sessionId>:<runEpoch>`. It never spawns or kills: an attach
//! is a window on the run's own process, a detach closes the window and leaves the run going.
//!
//! What it refuses (Node's order): an epoch that is not the live one (a restart replaced the
//! process); a lease that is not the current controller (two viewers never type into each other's
//! session); an input chunk over 8 KiB. A returning viewer gets at most 64 KiB of the screen, cut
//! at a line start.
//!
//! Scope: one gateway per open folder (owned by [`crate::company::folder::Folder`], Node: one per
//! company runtime); a lease per run key; nothing per socket or per Node generation.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use base64::Engine as _;

use crate::company::error::Failure;
use crate::company::folder::Folder;
use crate::company::proc::{TerminalControl, pty_control};

/// `MAX_SNAPSHOT_BYTES`: a reattached viewer replays at most this much of the screen.
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;
/// `COMPANY_TERMINAL_INPUT_MAX_BYTES`.
const INPUT_MAX_BYTES: usize = 8 * 1024;
/// `COMPANY_DEFAULT_TERMINAL_COLS` / `ROWS`: the size every run's PTY starts with.
pub const DEFAULT_COLS: f64 = 120.0;
/// See [`DEFAULT_COLS`].
pub const DEFAULT_ROWS: f64 = 32.0;
const STALE_LEASE: &str = "Lease của bộ điều khiển terminal đã cũ hoặc không thuộc về kết nối này.";

/// Whether a run is live (`isLive`); tests replace the folder's own runs.
pub type Probe = Arc<dyn Fn(&str, f64) -> bool + Send + Sync>;

/// What an attach grants (`CompanyTerminalHandle`).
#[derive(Debug, Clone, PartialEq)]
pub struct Handle {
    /// The viewer's control lease.
    pub lease_id: String,
    /// The size the PTY has now.
    pub cols: f64,
    /// See [`Handle::cols`].
    pub rows: f64,
    /// The seq of the screen: every frame after it is newer.
    pub seq: i64,
    /// The screen, base64, at most 64 KiB.
    pub data: String,
}

/// JS `String(number)` for an epoch.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        n.to_string()
    }
}

/// `runnerPtySessionId`.
#[must_use]
pub fn key(session_id: &str, run_epoch: f64) -> String {
    format!("{session_id}:{}", js_number(run_epoch))
}

/// `boundFramebuffer`: the newest 64 KiB, from the first line start inside them.
#[must_use]
pub fn bound_framebuffer(base64: &str) -> String {
    let engine = &base64::engine::general_purpose::STANDARD;
    let Ok(bytes) = engine.decode(base64) else {
        return base64.to_owned();
    };
    if bytes.len() <= MAX_SNAPSHOT_BYTES {
        return base64.to_owned();
    }
    let tail = &bytes[bytes.len() - MAX_SNAPSHOT_BYTES..];
    let start = tail.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1);
    engine.encode(&tail[start..])
}

fn stale() -> Failure {
    Failure::new("invalid_terminal_lease", STALE_LEASE)
}

/// The viewer leases of one folder's runs.
#[derive(Default)]
pub struct Gateway {
    leases: Mutex<HashMap<String, String>>,
    control: OnceLock<Arc<dyn TerminalControl>>,
    probe: OnceLock<Probe>,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateway").finish_non_exhaustive()
    }
}

impl Gateway {
    fn leases(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.leases.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the PTY and the liveness of runs (tests; before the first use).
    pub fn configure(&self, control: Arc<dyn TerminalControl>, probe: Probe) {
        let _ = self.control.set(control);
        let _ = self.probe.set(probe);
    }

    fn control(&self) -> Arc<dyn TerminalControl> {
        Arc::clone(self.control.get_or_init(pty_control))
    }

    fn is_live(&self, folder: &Folder, session_id: &str, run_epoch: f64) -> bool {
        if let Some(probe) = self.probe.get() {
            return probe(session_id, run_epoch);
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an integral epoch; a fraction never matches"
        )]
        let epoch = run_epoch as i64;
        run_epoch.fract() == 0.0 && folder.runs.live(session_id, epoch).is_some()
    }

    fn is_live_key(&self, folder: &Folder, key: &str) -> bool {
        key.rsplit_once(':')
            .and_then(|(session, epoch)| Some((session, epoch.parse::<f64>().ok()?)))
            .is_some_and(|(session, epoch)| self.is_live(folder, session, epoch))
    }

    /// `assertLive`.
    ///
    /// # Errors
    /// `terminal_session_not_live` with Node's message.
    pub fn assert_live(
        &self,
        folder: &Folder,
        session_id: &str,
        run_epoch: f64,
    ) -> Result<(), Failure> {
        if self.is_live(folder, session_id, run_epoch) {
            return Ok(());
        }
        Err(Failure::new(
            "terminal_session_not_live",
            format!(
                "Session {session_id} has no live run at epoch {}; its terminal is not available.",
                js_number(run_epoch)
            ),
        ))
    }

    fn assert_controller(&self, key: &str, lease_id: &str) -> Result<(), Failure> {
        if self.leases().get(key).map(String::as_str) == Some(lease_id) {
            return Ok(());
        }
        Err(stale())
    }

    /// `attach`: resizes first when asked for another size, reads the screen, then moves the
    /// lease to this viewer; `on_grant` hears the lease before the handle is returned.
    ///
    /// # Errors
    /// `terminal_session_not_live`; the PTY's failure.
    pub async fn attach(
        &self,
        folder: &Folder,
        session_id: &str,
        run_epoch: f64,
        size: (Option<f64>, Option<f64>),
        on_grant: impl FnOnce(&str) + Send,
    ) -> Result<Handle, Failure> {
        self.assert_live(folder, session_id, run_epoch)?;
        let key = key(session_id, run_epoch);
        let (cols, rows) = (
            size.0.unwrap_or(DEFAULT_COLS),
            size.1.unwrap_or(DEFAULT_ROWS),
        );
        let control = self.control();
        // Node compares with the size the run started with, so a non-default attach resizes.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "integers from 1 to 1000, checked by the callers"
        )]
        if cols != DEFAULT_COLS || rows != DEFAULT_ROWS {
            control.resize(&key, cols as u16, rows as u16).await?;
        }
        // The screen is read before the lease moves; its seq comes with it.
        let screen = control.snapshot(&key).await?;
        self.assert_live(folder, session_id, run_epoch)?;
        let lease_id = crate::discovery::random_uuid()
            .map_err(|e| Failure::new("company_command_failed", e.to_string()))?;
        {
            let mut leases = self.leases();
            // Runs forget their leases when they end (`forget_run`); an attach also drops the
            // leases of runs that are gone, so the map holds at most the live runs and this one.
            leases.retain(|held, _| self.is_live_key(folder, held));
            leases.insert(key, lease_id.clone());
            // Heard under the lease map: grants reach the viewer claims in the order they were
            // made, so the claim follows the lease that controls the PTY.
            on_grant(&lease_id);
        }
        Ok(Handle {
            lease_id,
            cols,
            rows,
            seq: screen.seq,
            data: bound_framebuffer(&screen.data),
        })
    }

    /// `write`: only the controller's own keystrokes, never buffered.
    ///
    /// # Errors
    /// `terminal_session_not_live`, `invalid_terminal_lease`, `terminal_input_too_large`.
    pub async fn write(
        &self,
        folder: &Folder,
        session_id: &str,
        run_epoch: f64,
        data: &str,
        lease_id: &str,
    ) -> Result<(), Failure> {
        let key = key(session_id, run_epoch);
        self.assert_live(folder, session_id, run_epoch)?;
        self.assert_controller(&key, lease_id)?;
        if data.len() > INPUT_MAX_BYTES {
            return Err(Failure::new(
                "terminal_input_too_large",
                format!("A terminal input chunk may not exceed {INPUT_MAX_BYTES} bytes."),
            ));
        }
        self.control().write(&key, data).await
    }

    /// `resize`.
    ///
    /// # Errors
    /// `terminal_session_not_live`, `invalid_terminal_lease`; the PTY's failure.
    pub async fn resize(
        &self,
        folder: &Folder,
        session_id: &str,
        run_epoch: f64,
        size: (u16, u16),
        lease_id: &str,
    ) -> Result<(), Failure> {
        let key = key(session_id, run_epoch);
        self.assert_live(folder, session_id, run_epoch)?;
        self.assert_controller(&key, lease_id)?;
        self.control().resize(&key, size.0, size.1).await
    }

    /// `detach`: releases the viewer; the run keeps its process.
    ///
    /// # Errors
    /// `terminal_not_attached`; `invalid_terminal_lease` for another viewer's lease.
    pub fn detach(&self, session_id: &str, run_epoch: f64, lease_id: &str) -> Result<(), Failure> {
        let key = key(session_id, run_epoch);
        let mut leases = self.leases();
        let Some(held) = leases.get(&key) else {
            return Err(Failure::new(
                "terminal_not_attached",
                format!("No terminal is attached for {session_id}."),
            ));
        };
        if held != lease_id {
            return Err(stale());
        }
        leases.remove(&key);
        Ok(())
    }

    /// `hasViewer`.
    #[must_use]
    pub fn has_viewer(&self, session_id: &str, run_epoch: f64) -> bool {
        self.leases().contains_key(&key(session_id, run_epoch))
    }

    /// `forgetRun`: the run ended, so its viewer lease goes. Never signals the process.
    pub fn forget_run(&self, session_id: &str, run_epoch: f64) {
        self.leases().remove(&key(session_id, run_epoch));
    }
}

#[cfg(test)]
#[path = "gateway_tests.rs"]
pub(crate) mod tests;
