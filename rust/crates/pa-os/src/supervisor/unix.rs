//! POSIX side of the supervisor: `/proc` where it exists (Linux), `ps`
//! elsewhere (macOS), signals through `kill`. Everything external is an argv
//! spawn of an absolute path (`/bin`, then `/usr/bin`) bounded by
//! [`super::COMMAND_TIMEOUT`]; there are no C bindings.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::COMMAND_TIMEOUT;
use super::os::{
    Containment, ParentLink, ProbeResult, ProcessIdentity, Signal, SignalTarget, StartTimeSource,
    basename, same_start_time,
};
use super::procfs::{TOOL_DIRS, exe_image_name, parse_proc_stat, parse_ps_line, tool_path};

/// `kill` or `ps` by absolute path.
fn tool(name: &str) -> io::Result<Command> {
    tool_path(name, &TOOL_DIRS, Path::is_file)
        .map(Command::new)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{name} is in neither /bin nor /usr/bin"),
            )
        })
}

/// Clock ticks per second of `/proc` start times (`USER_HZ`), 100 on every
/// Linux ABI the board runs on. Both sides of a comparison use it.
const CLOCK_TICKS_PER_SECOND: u64 = 100;

fn has_procfs() -> bool {
    Path::new("/proc/self/stat").exists()
}

pub(super) fn probe(pid: u32) -> ProbeResult {
    if has_procfs() {
        probe_procfs(pid)
    } else {
        probe_ps(pid)
    }
}

fn probe_procfs(pid: u32) -> ProbeResult {
    let stat = match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return ProbeResult::Absent,
        Err(error) => {
            return ProbeResult::Unknown(format!("cannot read /proc/{pid}/stat: {error}"));
        }
    };
    let Some(stat) = parse_proc_stat(&stat) else {
        return ProbeResult::Unknown("unparsable /proc stat".to_owned());
    };
    // A zombie is dead; its PID cannot be reused until it is reaped.
    if matches!(stat.state, 'Z' | 'X') {
        return ProbeResult::Absent;
    }
    // An unreadable link (another user's or a non-dumpable process, a kernel
    // thread) leaves only comm, which the kernel cuts to 15 bytes.
    let exe = fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|exe| exe_image_name(&exe.to_string_lossy()).to_owned());
    let image_name_truncated = exe.is_none();
    let image_name = exe.unwrap_or(stat.comm);
    let start_time_ms = boot_time_seconds()
        .map(|boot| boot * 1_000 + stat.start_ticks * (1_000 / CLOCK_TICKS_PER_SECOND));
    ProbeResult::Running(ProcessIdentity {
        pid,
        image_name,
        image_name_truncated,
        start_time_ms,
        start_time_source: StartTimeSource::ProcTicks,
        process_group_id: Some(stat.process_group_id),
    })
}

/// Read once: the kernel derives `btime` from the wall clock, so two reads
/// can differ by a second, and start times of one process table must be
/// comparable exactly (parent before child).
fn boot_time_seconds() -> Option<u64> {
    static BOOT_TIME: OnceLock<u64> = OnceLock::new();
    if let Some(boot) = BOOT_TIME.get() {
        return Some(*boot);
    }
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let boot = stat
        .lines()
        .find_map(|line| line.strip_prefix("btime"))?
        .trim()
        .parse()
        .ok()?;
    Some(*BOOT_TIME.get_or_init(|| boot))
}

/// macOS and other systems without `/proc`: `ps` gives an elapsed time, so
/// the start time is derived at one-second resolution (hence the tolerance).
fn probe_ps(pid: u32) -> ProbeResult {
    let pid_arg = pid.to_string();
    let output = match tool("ps").and_then(|mut ps| {
        run_bounded(ps.args(["-o", "pid=,ppid=,pgid=,stat=,etime=,comm=", "-p", &pid_arg]))
    }) {
        Ok(output) => output,
        Err(error) => return ProbeResult::Unknown(format!("ps failed: {error}")),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    // ps prints nothing (and exits 1) for a PID that does not exist.
    let Some(line) = text.lines().find(|line| !line.trim().is_empty()) else {
        return ProbeResult::Absent;
    };
    let Some(ps) = parse_ps_line(line).filter(|ps| ps.pid == pid) else {
        return ProbeResult::Unknown("unparsable ps output".to_owned());
    };
    if ps.state.starts_with('Z') {
        return ProbeResult::Absent;
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| u64::try_from(since.as_millis()).ok());
    ProbeResult::Running(ProcessIdentity {
        pid,
        image_name: basename(&ps.command).to_owned(),
        image_name_truncated: false,
        start_time_ms: now_ms.map(|now| now.saturating_sub(ps.elapsed_seconds * 1_000)),
        start_time_source: StartTimeSource::PsElapsed,
        process_group_id: Some(ps.process_group_id),
    })
}

pub(super) fn parent_links() -> io::Result<Vec<ParentLink>> {
    if has_procfs() {
        procfs_links()
    } else {
        ps_links()
    }
}

fn procfs_links() -> io::Result<Vec<ParentLink>> {
    let mut links = Vec::new();
    for entry in fs::read_dir("/proc")? {
        let Some(pid) = entry
            .ok()
            .and_then(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        else {
            continue;
        };
        // A process may exit between the listing and the read.
        let Some(stat) = fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| parse_proc_stat(&stat))
        else {
            continue;
        };
        links.push(ParentLink {
            pid,
            parent_pid: stat.parent_pid,
        });
    }
    Ok(links)
}

fn ps_links() -> io::Result<Vec<ParentLink>> {
    let output = run_bounded(tool("ps")?.args(["-A", "-o", "pid=,ppid="]))?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let parent_pid = fields.next()?.parse().ok()?;
            Some(ParentLink { pid, parent_pid })
        })
        .collect())
}

pub(super) fn signal(target: SignalTarget, signal: Signal) -> io::Result<()> {
    let name = match signal {
        Signal::Terminate => "TERM",
        Signal::Kill => "KILL",
    };
    let id = match target {
        SignalTarget::Process { pid, start_time_ms } => {
            // Without a handle to pin the PID, identity is re-read right before the signal.
            match probe(pid) {
                ProbeResult::Running(identity)
                    if identity.start_time_ms.is_some_and(|start| {
                        same_start_time(start_time_ms, start, identity.start_time_source)
                    }) =>
                {
                    pid.to_string()
                }
                _ => {
                    return Err(io::Error::other(format!(
                        "PID {pid} exited or now belongs to another process"
                    )));
                }
            }
        }
        SignalTarget::Group(group) => format!("-{group}"),
    };
    let output = run_bounded(tool("kill")?.args(["-s", name, "--", &id]))?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "kill exited with {}",
            output.status
        )));
    }
    Ok(())
}

/// POSIX has no kill-on-close container reachable without C bindings; trees
/// are taken down through their process group instead.
#[expect(
    clippy::unnecessary_wraps,
    reason = "same signature as the Windows side"
)]
pub(super) fn contain(_pid: u32, _start_time_ms: u64) -> io::Result<Option<Box<dyn Containment>>> {
    Ok(None)
}

pub(super) fn own_process_group() -> Option<u32> {
    match probe(std::process::id()) {
        ProbeResult::Running(identity) => identity.process_group_id,
        ProbeResult::Absent | ProbeResult::Unknown(_) => None,
    }
}

struct CommandOutput {
    status: ExitStatus,
    stdout: Vec<u8>,
}

/// Runs an argv command with no stdin, killing it at [`COMMAND_TIMEOUT`]: a
/// wedged tool must not wedge the supervisor.
fn run_bounded(command: &mut Command) -> io::Result<CommandOutput> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take();
    // Read on a thread so a full pipe can never stall the wait below.
    let reader = thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut stdout) = stdout {
            let _ = stdout.read_to_end(&mut buffer);
        }
        buffer
    });
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "command timed out"));
        }
        thread::sleep(Duration::from_millis(5));
    };
    let stdout = reader
        .join()
        .map_err(|_| io::Error::other("output reader panicked"))?;
    Ok(CommandOutput { status, stdout })
}
