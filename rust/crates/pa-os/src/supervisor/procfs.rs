//! Parsers for `/proc/<pid>/stat` and `ps` output, and the POSIX tool
//! lookup; pure, so they are tested on every platform.

use std::path::{Path, PathBuf};

/// Where the POSIX side looks for `kill` and `ps`, in order.
pub(crate) const TOOL_DIRS: [&str; 2] = ["/bin", "/usr/bin"];

/// The first `<dir>/<name>` of `dirs` that `exists`. Never a bare name: a
/// PATH lookup could run a same-named program planted earlier on PATH.
pub(crate) fn tool_path(
    name: &str,
    dirs: &[&str],
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| PathBuf::from(format!("{dir}/{name}")))
        .find(|path| exists(path))
}

/// The fields of `/proc/<pid>/stat` the supervisor reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcStat {
    pub(crate) comm: String,
    pub(crate) state: char,
    pub(crate) parent_pid: u32,
    pub(crate) process_group_id: u32,
    pub(crate) start_ticks: u64,
}

/// One line of `ps -o pid=,ppid=,pgid=,stat=,etime=,comm=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PsLine {
    pub(crate) pid: u32,
    pub(crate) parent_pid: u32,
    pub(crate) process_group_id: u32,
    pub(crate) state: String,
    pub(crate) elapsed_seconds: u64,
    pub(crate) command: String,
}

/// The comm field is parenthesised and may itself contain spaces and
/// parentheses, so everything else is read after the LAST `)`.
pub(crate) fn parse_proc_stat(stat: &str) -> Option<ProcStat> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    Some(ProcStat {
        comm,
        state: fields.first()?.chars().next()?,
        parent_pid: fields.get(1)?.parse().ok()?,
        process_group_id: fields.get(2)?.parse().ok()?,
        start_ticks: fields.get(19)?.parse().ok()?,
    })
}

/// `ps` elapsed time, `[[dd-]hh:]mm:ss`, in seconds.
pub(crate) fn parse_elapsed_seconds(etime: &str) -> Option<u64> {
    let (days, clock) = match etime.split_once('-') {
        Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
        None => (0, etime),
    };
    let parts: Vec<u64> = clock
        .split(':')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let (hours, minutes, seconds) = match parts.as_slice() {
        [minutes, seconds] => (0, *minutes, *seconds),
        [hours, minutes, seconds] => (*hours, *minutes, *seconds),
        _ => return None,
    };
    Some(days * 86_400 + hours * 3_600 + minutes * 60 + seconds)
}

/// The command is last because it may contain spaces.
pub(crate) fn parse_ps_line(line: &str) -> Option<PsLine> {
    let mut rest = line;
    let pid = take_token(&mut rest)?.parse().ok()?;
    let parent_pid = take_token(&mut rest)?.parse().ok()?;
    let process_group_id = take_token(&mut rest)?.parse().ok()?;
    let state = take_token(&mut rest)?.to_owned();
    let elapsed_seconds = parse_elapsed_seconds(take_token(&mut rest)?)?;
    let command = rest.trim();
    if command.is_empty() {
        return None;
    }
    Some(PsLine {
        pid,
        parent_pid,
        process_group_id,
        state,
        elapsed_seconds,
        command: command.to_owned(),
    })
}

/// Image basename from the text of the `/proc/<pid>/exe` link. The kernel
/// appends " (deleted)" once the executable was unlinked or replaced (an
/// upgrade while it runs); the image is still the one it started as.
pub(crate) fn exe_image_name(link: &str) -> &str {
    let path = link.strip_suffix(" (deleted)").unwrap_or(link);
    path.rsplit('/').next().unwrap_or(path)
}

fn take_token<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let (token, tail) = trimmed.split_at(end);
    *rest = tail;
    Some(token)
}
