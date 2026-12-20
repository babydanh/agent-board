//! The company terminal plane, ported from `server/src/company/companyTerminalGateway.ts`
//! (`RunnerTerminalGateway`) and `server/src/company/terminalSessions.ts` (`TerminalSessions`), with the
//! two lines of `companyRuntime.ts` that stamp a run's output and exit frames (`onRunnerEvent`
//! `terminal_data`, `onPtyEvent` `exit`) (task 3.9, port-only, design §12b.2 P).
//!
//! [`RunnerTerminalGateway`] is the company's terminal. A session's terminal IS the runner's PTY
//! (`<sessionId>:<runEpoch>`, [`runner_pty_session_id`]): attaching a viewer never spawns and detaching
//! a viewer never stops the run. It refuses an epoch that is not the live one (a restart already
//! replaced the process, so an old lease must not type into the new one), a lease that is not the
//! current controller, and input over [`TERMINAL_INPUT_MAX_BYTES`]; a replay holds at most
//! [`MAX_SNAPSHOT_BYTES`] of the framebuffer, cut on a line start ([`bound_framebuffer`]).
//! [`TerminalSessions`] owns its PTYs instead (one per session run, spawned at the first attach and
//! killed at detach); Node builds it only for standalone terminals and their tests.
//!
//! Scope:
//! - The plane object: per folder. Node builds one `RunnerTerminalGateway` per `CompanyRuntime`, which
//!   exists once per canonical workspace (its execution owner); a follower surface has none.
//! - Lease: per run (`sessionId`, `runEpoch`). One controller lease at a time and the last attach wins.
//!   The lease is NOT bound to a socket here: whoever presents the current lease id controls the
//!   PTY. Which socket holds it is the per-socket egress gate's record (Node `egress.ts`
//!   `CompanyClientGate`, granted from the attach reply), not part of this module.
//! - Seq: per run. It starts at 1 for every epoch, never restarts while the run lives (a viewer that
//!   detaches and attaches again sees every later frame as newer), and is dropped by
//!   [`RunnerTerminalGateway::forget_run`]. Every stamped frame (replay, data, closed) takes the next one.
//! - Nothing is per Node generation: leases, seqs and mirrors live in memory only, so a restarted
//!   server starts with none and every viewer attaches again.
//!
//! Decisions (differences from Node):
//! - No PTY and no helper process here (`pa-domain` is IO-free): the host implements [`TerminalPty`]
//!   (write, resize, kill) and [`TerminalSpawner`] (Node's `resolveSpawnSpec` + `spawnPty`, which answers
//!   the size the PTY started with). The headless screen is [`TerminalMirror`] (`new`, `feed`, `resize`,
//!   `snapshot`, the shape of `pa_os::term_mirror::TermMirror`, which `pa-server` plugs in through a
//!   newtype because of the orphan rule). In Node the mirror lives in the PTY helper and the gateway
//!   asks `client.snapshot`; here the plane owns one mirror per run and feeds it in `output`, so a
//!   replay holds exactly the output stamped before it (the invariant `pa_os::pty` keeps). A host
//!   whose helper keeps its own mirror can implement the trait as a handle to it.
//! - Liveness: Node asks the runtime (`isLive`, `size`, `liveEpoch` callbacks); here the runtime
//!   registers each live run with [`RunnerTerminalGateway::open_run`] (one live epoch per session, as
//!   Node's `runs.get(sessionId)?.runEpoch === runEpoch`) and drops it with `forget_run` on exit. Opening
//!   a newer epoch replaces the older run at once, its lease and seq included.
//! - Size: Node's runtime answers `size()` with the start size (120x32) forever, so a sized attach
//!   resizes again every time and an unsized attach after a viewer resize reports 120x32 while the
//!   PTY stays resized. Here the run's size is the start size updated by every resize the plane
//!   applies (PTY first, then mirror), so an attach resizes only on a real change and reports the
//!   PTY's actual size. Sizes are `u16` (the mirror's); the caller converts the wire's integers.
//! - Synchronous API under `&mut self`: Node re-checks liveness after the awaited snapshot; nothing
//!   can interleave here, so one check is enough. `onLeaseGranted` is not ported: `attach` returns the
//!   lease before any other frame can be stamped, so the caller grants egress before it sends.
//! - Lease and PTY ids come from [`IdSource`] instead of `randomUUID()`.
//! - `next_seq`, `output` and `closed` on a run that is not live return `None` (Node's `nextSeq` would
//!   start a counter for any key; its runtime only calls it for live runs). A missing exit code
//!   reads `undefined`, as Node's `String(undefined)`.
//! - Peek returns the bounded screen text at once (Node hands out a lazy `snapshot()`). Decoding the
//!   relayed output is [`Utf8ChunkDecoder`] (Node's `StringDecoder`); subscribing to the PTY host's
//!   events, filtering them by run and unsubscribing (`onData`/`onExit`) is `pa-server` plumbing
//!   (Decision: deferred), since the plane's frames are already keyed by run.
//! - `TerminalSessions` keeps its bindings in a `BTreeMap` keyed by (session, epoch), so `dispose` and
//!   the stale-epoch hint go in key order where Node uses insertion order. It keeps Node's
//!   behaviour that a first attach reports the requested size while the PTY and mirror stay at the
//!   spawn size, and a re-attach changes the reported size without resizing.
//!
//! Node cases ported (`companyTerminalGateway.test.ts`, 8, three of them in part):
//! - "replays the framebuffer on attach, newer than every frame sent before it"
//! - "keeps counting across a detach, so a reattached viewer accepts the new replay"
//! - "replays only the newest lines of a large framebuffer, from a line start"
//! - "TC-SHARE-36 gives the screen as text without taking the viewer lease or sending anything"
//! - "TC-SHARE-37 is absent when the session has no live run"
//! - "TC-SHARE-38 relays only the output of this run, decoded, and stops after unsubscribe"
//!   (decoding and the per-run keying; unsubscribing is host plumbing)
//! - "TC-SHARE-39 keeps a multi-byte character split across two chunks whole"
//! - "TC-SHARE-40 reports the exit of this run" (the closed frame; the listener is host plumbing)
//!
//! Node cases ported (`companyTerminal.test.ts`, 6 of 9, against fakes; the real-PTY spawn, the PTY
//! ceiling and the process supervisor cases belong to `pa-os`):
//! - "rejects writes against a stale run epoch"
//! - "refuses terminal input when its control lease was superseded"
//! - "rejects resize when the controller lease has been superseded"
//! - "rejects detach when the controller lease has been superseded"
//! - "keeps one PTY per session when a second viewer attaches"
//! - "streams sequenced output and releases the session when the PTY dies"
//!
//! `companyTerminalSnapshot.test.ts` (TC-TERM-SNAP-01) scores the mirror itself and belongs to `pa-os`.

mod frame;
mod gateway;
mod sessions;
#[cfg(test)]
mod tests;

pub use frame::{Utf8ChunkDecoder, bound_framebuffer};
pub use gateway::{PeekScreen, RunnerTerminalGateway};
pub use sessions::TerminalSessions;

use pa_protocol::messages::TerminalSnapshotMessage;

#[cfg(doc)]
use crate::company::engine::IdSource;
use crate::company::state::CompanyError;

/// A reattached viewer replays at most this many bytes of the framebuffer (Node
/// `MAX_SNAPSHOT_BYTES`).
pub const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;
/// Largest terminal input chunk, in UTF-8 bytes (Node `COMPANY_TERMINAL_INPUT_MAX_BYTES`).
pub const TERMINAL_INPUT_MAX_BYTES: usize = 8 * 1024;
/// Columns a company PTY starts with (Node `COMPANY_DEFAULT_TERMINAL_COLS`).
pub const DEFAULT_TERMINAL_COLS: u16 = 120;
/// Rows a company PTY starts with (Node `COMPANY_DEFAULT_TERMINAL_ROWS`).
pub const DEFAULT_TERMINAL_ROWS: u16 = 32;

/// The PTY operations a viewer reaches, keyed by the PTY helper's session id (Node `PtyClient`).
pub trait TerminalPty {
    /// Types `data` into the PTY.
    ///
    /// # Errors
    /// The host's failure, as a [`CompanyError`].
    fn write(&mut self, pty_id: &str, data: &str) -> Result<(), CompanyError>;
    /// Resizes the PTY.
    ///
    /// # Errors
    /// The host's failure, as a [`CompanyError`].
    fn resize(&mut self, pty_id: &str, cols: u16, rows: u16) -> Result<(), CompanyError>;
    /// Stops the PTY and its process.
    ///
    /// # Errors
    /// The host's failure, as a [`CompanyError`].
    fn kill(&mut self, pty_id: &str) -> Result<(), CompanyError>;
}

/// A PTY host that also starts PTYs, for [`TerminalSessions`].
pub trait TerminalSpawner: TerminalPty {
    /// Resolves what to launch for this session run and starts it as PTY `pty_id` (Node
    /// `resolveSpawnSpec` then `spawnPty`); answers the size the PTY was started with.
    ///
    /// # Errors
    /// The host's failure (`pty_capacity_reached`, …), as a [`CompanyError`].
    fn spawn(
        &mut self,
        session_id: &str,
        run_epoch: i64,
        pty_id: &str,
    ) -> Result<TerminalSize, CompanyError>;
}

/// The headless screen of one PTY, fed with the bytes the viewers receive (the shape of
/// `pa_os::term_mirror::TermMirror`).
pub trait TerminalMirror {
    /// A blank mirror of `cols` x `rows`.
    fn new(cols: u16, rows: u16) -> Self
    where
        Self: Sized;
    /// Parses PTY output into the mirror.
    fn feed(&mut self, bytes: &[u8]);
    /// Resizes the mirror.
    fn resize(&mut self, cols: u16, rows: u16);
    /// The escape sequences that rebuild this screen in a fresh terminal of the same size.
    fn snapshot(&mut self) -> String;
}

/// A terminal size in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
}

/// What an attach grants (Node `CompanyTerminalHandle`).
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalHandle {
    /// The controller lease; the last attach for a run wins.
    pub lease_id: String,
    /// Columns of the terminal the viewer gets.
    pub cols: u16,
    /// Rows of the terminal the viewer gets.
    pub rows: u16,
    /// The screen and scrollback (base64) to paint before any live frame, with a seq newer than
    /// every frame stamped before the attach; `None` where the framebuffer is not replayed.
    pub replay: Option<TerminalSnapshotMessage>,
}

/// The PTY helper session id a run owns, the key `OmpRunner` builds (Node `runnerPtySessionId`).
#[must_use]
pub fn runner_pty_session_id(session_id: &str, run_epoch: i64) -> String {
    format!("{session_id}:{run_epoch}")
}

/// A lease that is not the current controller's.
fn invalid_lease() -> CompanyError {
    CompanyError::new(
        "invalid_terminal_lease",
        "Lease của bộ điều khiển terminal đã cũ hoặc không thuộc về kết nối này.",
    )
}

/// An exit code as Node's `String(exitCode)` prints it.
fn exit_code_text(exit_code: Option<i64>) -> String {
    exit_code.map_or_else(|| "undefined".to_owned(), |code| code.to_string())
}
