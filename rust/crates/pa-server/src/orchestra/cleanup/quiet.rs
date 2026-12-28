//! Claude Code sessions left open for long. Nothing is closed but what the user ticked and, looked
//! at again at the press, is still idle with no command of its own running.

use std::collections::HashSet;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use pa_orchestra::contract::tidy::{KeptSession, Quiet, QuietSession, Slept};

use crate::orchestra::feature::Context;
use crate::orchestra::sessions::{claude, homes, own};

/// How long a session is left alone before it is listed.
const QUIET: i64 = 30 * 60_000;
/// `etime` counts whole seconds.
const START_SLACK: i64 = 2_000;
const ASK_TIMEOUT: Duration = Duration::from_secs(10);

const WORKING: &str = "Đang làm";
const ASKING: &str = "Đang chờ bạn trả lời";
const COMMAND: &str = "Đang có lệnh chạy";
const UNKNOWN: &str = "Chưa rõ đang làm gì";
const GONE: &str = "Không còn phiên này";
const REFUSED: &str = "Không tắt được";
const SLEPT: &str = "Orchestra đã tắt phiên này cho nhẹ máy. Mở lại: claude --resume";
const NO_TABLE: &str = "Không đọc được danh sách tiến trình";

/// One line of the process table. Its command line is looked at, never kept or shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::orchestra) struct Proc {
    pub(super) pid: u32,
    pub(super) parent: u32,
    pub(super) bytes: u64,
    /// How long it has run, where the table says.
    pub(super) seconds: Option<u64>,
    /// The command line names Claude Code: a record's number may have gone to another program.
    pub(super) claude: bool,
    /// A shell Claude Code started for a command.
    pub(super) command: bool,
}

fn proc(pid: u32, parent: u32, bytes: u64, seconds: Option<u64>, line: &str) -> Proc {
    let command = line.contains("shell-snapshots");
    Proc {
        pid,
        parent,
        bytes,
        seconds,
        claude: !command && line.to_lowercase().contains("claude"),
        command,
    }
}

/// Seconds of `[[dd-]hh:]mm:ss`.
fn elapsed(text: &str) -> Option<u64> {
    let (days, clock) = text.split_once('-').unwrap_or(("0", text));
    let clock = clock
        .split(':')
        .try_fold(0u64, |all, part| Some(all * 60 + part.parse::<u64>().ok()?))?;
    Some(days.parse::<u64>().ok()? * 86_400 + clock)
}

/// Of `ps -A -ww -o pid=,ppid=,rss=,etime=,args=`.
pub(in crate::orchestra) fn parse_ps(text: &str) -> Vec<Proc> {
    let one = |line: &str| {
        let mut words = line.split_whitespace();
        let pid = words.next()?.parse().ok()?;
        let parent = words.next()?.parse().ok()?;
        let kib: u64 = words.next()?.parse().ok()?;
        let seconds = elapsed(words.next()?);
        let rest = words.collect::<Vec<_>>().join(" ");
        Some(proc(pid, parent, kib * 1024, seconds, &rest))
    };
    text.lines().filter_map(one).collect()
}

/// Of `Get-CimInstance Win32_Process` as JSON.
pub(super) fn parse_cim(text: &str) -> Vec<Proc> {
    let list: Vec<serde_json::Value> = serde_json::from_str(text).unwrap_or_default();
    let one = |item: &serde_json::Value| {
        let number = |key: &str| item[key].as_u64();
        let pid = u32::try_from(number("ProcessId")?).ok()?;
        let parent = u32::try_from(number("ParentProcessId")?).ok()?;
        let line = item["CommandLine"].as_str().unwrap_or_default();
        let bytes = number("WorkingSetSize")?;
        Some(proc(pid, parent, bytes, number("Seconds"), line))
    };
    list.iter().filter_map(one).collect()
}

fn hidden(program: &str) -> Command {
    #[cfg_attr(not(windows), expect(unused_mut, reason = "only Windows adds a flag"))]
    let mut command = Command::new(program);
    // CREATE_NO_WINDOW: no console flashes up over the app.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command
}

async fn table() -> Option<Vec<Proc>> {
    let mut command = if cfg!(windows) {
        let query = "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,\
                     WorkingSetSize,CommandLine,@{n='Seconds';e={[long]((Get-Date)-\
                     $_.CreationDate).TotalSeconds}} | ConvertTo-Json -Compress";
        let mut command = hidden("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", query]);
        command
    } else {
        let mut command = hidden("ps");
        command.args(["-A", "-ww", "-o", "pid=,ppid=,rss=,etime=,args="]);
        command
    };
    command.stdin(Stdio::null()).kill_on_drop(true);
    let done = tokio::time::timeout(ASK_TIMEOUT, command.output()).await;
    let out = done.ok()?.ok().filter(|out| out.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let parse = if cfg!(windows) { parse_cim } else { parse_ps };
    Some(parse(&text))
}

/// The memory of `pid` and everything under it, and whether a command of it runs.
fn under(table: &[Proc], pid: u32) -> (u64, bool) {
    let mut seen = HashSet::from([pid]);
    let mut todo = vec![pid];
    let (mut bytes, mut command) = (0, false);
    while let Some(next) = todo.pop() {
        for one in table {
            if one.pid == next {
                bytes += one.bytes;
                command |= one.command;
            }
            if one.parent == next && seen.insert(one.pid) {
                todo.push(one.pid);
            }
        }
    }
    (bytes, command)
}

fn why_not(status: &str, command: bool) -> Option<&'static str> {
    match status {
        _ if command => Some(COMMAND),
        "idle" => None,
        "busy" => Some(WORKING),
        "waiting" => Some(ASKING),
        _ => Some(UNKNOWN),
    }
}

/// The records whose program runs, each with the memory it takes and whether a command of it runs.
pub(in crate::orchestra) fn running<'a>(
    records: &'a [claude::Record],
    table: &[Proc],
    now: i64,
) -> Vec<(&'a claude::Record, u64, bool)> {
    // A process that began after the record was last written did not write it.
    let began_before = |one: &Proc, written: i64| {
        let ago = one.seconds.and_then(|s| i64::try_from(s).ok());
        ago.is_none_or(|s| now - s.saturating_mul(1000) <= written + START_SLACK)
    };
    let ours = |record: &claude::Record| {
        table
            .iter()
            .any(|one| one.pid == record.pid && one.claude && began_before(one, record.written))
    };
    let with = |record: &'a claude::Record| {
        let (bytes, command) = under(table, record.pid);
        (record, bytes, command)
    };
    records.iter().filter(|one| ours(one)).map(with).collect()
}

/// The quiet sessions among the records, each with its process.
pub(super) fn quiet(
    records: &[claude::Record],
    table: &[Proc],
    now: i64,
) -> Vec<(u32, QuietSession)> {
    let mut found: Vec<(u32, QuietSession)> = running(records, table, now)
        .into_iter()
        .filter(|(record, ..)| now - record.since >= QUIET)
        .map(|(record, bytes, command)| {
            let session = QuietSession {
                session_id: record.session_id.clone(),
                name: record.name.clone(),
                folder: record.folder.clone(),
                quiet_minutes: u64::try_from((now - record.since) / 60_000).unwrap_or(0),
                bytes: Some(bytes),
                reason: why_not(&record.status, command).map(str::to_owned),
            };
            (record.pid, session)
        })
        .collect();
    found.sort_by_key(|(_, session)| std::cmp::Reverse(session.quiet_minutes));
    found
}

async fn found(context: &Context, now: i64) -> Result<Vec<(u32, QuietSession)>, String> {
    let (records, table) = open(context).await?;
    Ok(quiet(&records, &table, now))
}

/// The records of sessions that are not the app's own, and the process table.
pub(in crate::orchestra) async fn open(
    context: &Context,
) -> Result<(Vec<claude::Record>, Vec<Proc>), String> {
    let dirs: Vec<_> = homes(context).into_iter().map(|home| home.dir).collect();
    let mine = own(&context.config.home);
    let read = move || dirs.iter().flat_map(|dir| claude::records(dir)).collect();
    let records = tokio::task::spawn_blocking(read).await;
    let mut records: Vec<claude::Record> = records.map_err(|error| error.to_string())?;
    records.retain(|record| !mine.contains(&record.session_id));
    let table = table().await.ok_or(NO_TABLE)?;
    Ok((records, table))
}

pub(super) async fn list(context: &Context, now: i64) -> Result<Quiet, String> {
    let found = found(context, now).await?;
    Ok(Quiet {
        items: found.into_iter().map(|(_, session)| session).collect(),
    })
}

/// Asks the program to end; its conversation is on disk and `--resume` goes on with it. `words` stay
/// in its terminal.
pub(in crate::orchestra) async fn end(pid: u32, words: &str) -> bool {
    let terminal = pa_os::terminal::of(pid);
    let pid = pid.to_string();
    let mut command = if cfg!(windows) {
        let mut command = hidden("taskkill.exe");
        command.args(["/PID", &pid, "/T", "/F"]);
        command
    } else {
        let mut command = hidden("kill");
        command.args(["-TERM", &pid]);
        command
    };
    command.stdin(Stdio::null()).kill_on_drop(true);
    let done = tokio::time::timeout(ASK_TIMEOUT, command.output()).await;
    let ended = done.is_ok_and(|out| out.is_ok_and(|out| out.status.success()));
    if ended && let Some(terminal) = terminal {
        // Only for the eye: the session has ended either way.
        let _ = terminal.restore(words);
    }
    ended
}

/// Looks again at the press: a session that started working meanwhile is left alone.
pub(super) async fn sleep(context: &Context, ids: &[String], now: i64) -> Result<Slept, String> {
    let found = found(context, now).await?;
    let mut done = Slept {
        slept: Vec::new(),
        kept: Vec::new(),
    };
    for id in ids {
        let one = found.iter().find(|(_, session)| &session.session_id == id);
        let why = match one {
            None => Some(GONE.to_owned()),
            Some((_, session)) if session.reason.is_some() => session.reason.clone(),
            Some((pid, _)) => (!end(*pid, SLEPT).await).then(|| REFUSED.to_owned()),
        };
        match why {
            None => done.slept.push(id.clone()),
            Some(reason) => done.kept.push(KeptSession {
                session_id: id.clone(),
                reason,
            }),
        }
    }
    Ok(done)
}

#[cfg(test)]
#[path = "quiet_tests.rs"]
mod tests;
