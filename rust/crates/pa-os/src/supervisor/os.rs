//! The OS seam of the supervisor: identity probes, parent links, signals and
//! tree containment. [`NativeOs`] is the real one; tests inject a fake.

use std::collections::HashSet;
use std::fmt::Debug;
use std::io;

/// Start-time slack of the coarsest source, `ps` (one-second resolution);
/// see [`StartTimeSource::tolerance_ms`] for the others.
pub const START_TIME_TOLERANCE_MS: u64 = 2_000;

/// Where a start time was read, which bounds how far two readings of one
/// process can differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartTimeSource {
    /// Win32 creation `FILETIME`, cut to milliseconds.
    FileTime,
    /// `/proc` start ticks offset by the boot time.
    ProcTicks,
    /// `ps` elapsed seconds subtracted from the wall clock.
    PsElapsed,
}

impl StartTimeSource {
    /// Largest difference between two readings of one process' start time,
    /// possibly taken by different processes (a persisted record).
    #[must_use]
    pub const fn tolerance_ms(self) -> u64 {
        match self {
            // Exact, cut to ms; one ms covers a writer that rounded instead.
            Self::FileTime => 1,
            // The ticks are exact; the whole-second boot time two processes
            // read can differ by one.
            Self::ProcTicks => 1_000,
            Self::PsElapsed => START_TIME_TOLERANCE_MS,
        }
    }

    /// Slack when ordering a child against its parent, both read now by
    /// this process: only `ps` rounding can make a child look older.
    const fn ordering_tolerance_ms(self) -> u64 {
        match self {
            Self::FileTime | Self::ProcTicks => 0,
            Self::PsElapsed => START_TIME_TOLERANCE_MS,
        }
    }
}

/// What the OS says about a running process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessIdentity {
    /// Process id.
    pub pid: u32,
    /// Executable basename.
    pub image_name: String,
    /// `image_name` is the kernel's `comm`, cut to 15 bytes, because the
    /// executable path could not be read: only that prefix can be compared.
    pub image_name_truncated: bool,
    /// Start time in ms since the Unix epoch, when the platform reports one.
    pub start_time_ms: Option<u64>,
    /// How `start_time_ms` was read.
    pub start_time_source: StartTimeSource,
    /// POSIX process group; `None` on Windows.
    pub process_group_id: Option<u32>,
}

/// Outcome of a probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeResult {
    /// The process runs.
    Running(ProcessIdentity),
    /// No such process (or it has exited and only a handle or zombie remains).
    Absent,
    /// The OS would not say; carries the reason.
    Unknown(String),
}

/// One parent-PID edge of the process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParentLink {
    /// Child process id.
    pub pid: u32,
    /// The PID the OS names as its parent (which may since have been reused).
    pub parent_pid: u32,
}

/// How hard to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// SIGTERM; on Windows there is no polite form, so this already kills.
    Terminate,
    /// SIGKILL / `TerminateProcess`.
    Kill,
}

/// What to signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalTarget {
    /// One process, only while it still has this start time.
    Process {
        /// Process id.
        pid: u32,
        /// Start time it must still have; checked right before the signal.
        start_time_ms: u64,
    },
    /// A POSIX process group (unsupported on Windows).
    Group(u32),
}

/// A kernel-held container for one tree (a Windows Job Object). Dropping it
/// while armed kills every process inside.
pub trait Containment: Send + Sync + Debug {
    /// Kills every process in the container.
    ///
    /// # Errors
    /// When the OS refuses.
    fn terminate(&self) -> io::Result<()>;
    /// Turns kill-on-close off, so dropping it leaves the tree running.
    ///
    /// # Errors
    /// When the OS refuses.
    fn disarm(&self) -> io::Result<()>;
}

/// Everything the supervisor asks of the operating system.
pub trait ProcessOs: Send + Sync {
    /// Identity of `pid` right now.
    fn probe(&self, pid: u32) -> ProbeResult;
    /// The parent edges of the whole process table.
    ///
    /// # Errors
    /// When the table cannot be read; the supervisor then kills no descendants.
    fn parent_links(&self) -> io::Result<Vec<ParentLink>> {
        Ok(Vec::new())
    }
    /// Sends `signal` to `target`.
    ///
    /// # Errors
    /// When the target is gone, changed identity, or the OS refuses.
    fn signal(&self, target: SignalTarget, signal: Signal) -> io::Result<()>;
    /// Puts the process in a fresh kill-on-close container, only while it
    /// still has `start_time_ms`. `None` where the platform has no such thing.
    ///
    /// # Errors
    /// When the process changed identity or cannot be assigned.
    fn contain(&self, _pid: u32, _start_time_ms: u64) -> io::Result<Option<Box<dyn Containment>>> {
        Ok(None)
    }
    /// This process' own POSIX group, which is never a kill target.
    fn own_process_group(&self) -> Option<u32> {
        None
    }
}

/// The real operating system.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeOs;

#[cfg(unix)]
use super::unix as platform;
#[cfg(windows)]
use super::windows as platform;

impl ProcessOs for NativeOs {
    fn probe(&self, pid: u32) -> ProbeResult {
        if pid == 0 {
            return ProbeResult::Absent;
        }
        platform::probe(pid)
    }
    fn parent_links(&self) -> io::Result<Vec<ParentLink>> {
        platform::parent_links()
    }
    fn signal(&self, target: SignalTarget, signal: Signal) -> io::Result<()> {
        platform::signal(target, signal)
    }
    fn contain(&self, pid: u32, start_time_ms: u64) -> io::Result<Option<Box<dyn Containment>>> {
        platform::contain(pid, start_time_ms)
    }
    fn own_process_group(&self) -> Option<u32> {
        platform::own_process_group()
    }
}

/// The last path component, on either separator.
pub(crate) fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Bytes of a Linux `comm` (`TASK_COMM_LEN` less its terminator).
const COMM_BYTES: usize = 15;

/// Whether `recorded` names the image `identity` runs; basenames,
/// case-insensitive (Windows volumes are). A truncated `comm` only proves
/// its prefix.
pub(crate) fn same_image(recorded: &str, identity: &ProcessIdentity) -> bool {
    let recorded = basename(recorded).as_bytes();
    let observed = basename(&identity.image_name).as_bytes();
    let recorded = if identity.image_name_truncated {
        recorded.get(..COMM_BYTES).unwrap_or(recorded)
    } else {
        recorded
    };
    recorded.eq_ignore_ascii_case(observed)
}

/// Whether `observed`, read from `source`, is the start time `expected`.
pub(crate) fn same_start_time(expected: u64, observed: u64, source: StartTimeSource) -> bool {
    expected.abs_diff(observed) <= source.tolerance_ms()
}

/// Descendants of a verified root, read just now, by parent chain: a child
/// counts only when it started no earlier than its parent (within the
/// source's ordering slack). Returns `(pid, start time)` pairs.
pub(crate) fn descendants(os: &dyn ProcessOs, root: &ProcessIdentity) -> Vec<(u32, u64)> {
    let Some(root_start_ms) = root.start_time_ms else {
        return Vec::new();
    };
    let Ok(links) = os.parent_links() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut seen = HashSet::from([root.pid]);
    let mut frontier = vec![(root.pid, root_start_ms)];
    while let Some((parent, parent_start)) = frontier.pop() {
        for link in links.iter().filter(|link| link.parent_pid == parent) {
            if !seen.insert(link.pid) {
                continue;
            }
            let ProbeResult::Running(identity) = os.probe(link.pid) else {
                continue;
            };
            // A child cannot predate its parent: an older "child" means the
            // parent PID was recycled after it was born, so it is a stranger.
            let slack = identity.start_time_source.ordering_tolerance_ms();
            let Some(start) = identity
                .start_time_ms
                .filter(|start| start.saturating_add(slack) >= parent_start)
            else {
                continue;
            };
            found.push((link.pid, start));
            frontier.push((link.pid, start));
        }
    }
    found
}
