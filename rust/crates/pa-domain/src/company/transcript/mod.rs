//! The omp session transcript reader, ported from `server/src/herdr/ompTranscript.ts` (task 3.9,
//! port-only, design §12b.2 P): a bounded read of a session file that says what its agent is using
//! (model, thinking level, declared and active tools, tool usage, skills read), and the board fields
//! derived from it. The whole file is ported; Node has no watcher or timer in it.
//!
//! Scope: per file. One call reads one transcript and returns a value; nothing is kept between
//! calls, and nothing is per Node generation or per socket.
//!
//! Decisions (differences from Node):
//! - The read goes through [`FileStore`] (`len`, `is_file`, `read_range`) instead of a file handle, so
//!   the size and the bytes are read by separate calls; a transcript that grows in between is read
//!   up to the size seen first (the half-written last line is skipped either way).
//! - Node throws plain `Error`s; they are [`TranscriptError`] here with Node's message text. A file that
//!   cannot be opened (missing, no access) is [`TranscriptError::Io`].
//! - Names with equal counts, and the tool list, are ordered by UTF-16 code unit like the JS
//!   comparison and default `sort()` (for ASCII names the same as byte order).
//! - Skills are returned in first-use order, one each, like the JS `Set`.
//!
//! Node cases ported (`ompTranscript.test.ts`):
//! - "reads the header, model, thinking, tool usage, and skills of a short transcript"
//! - "gives the board fields with MCP servers, active flags, and skills"
//! - "skips a half-written last line and any line that is not JSON"
//! - "refuses paths that are not absolute .jsonl files"
//! - "counts usage from the tail of a long transcript and reads the header from its head"
//! - "keeps the most used 50 tools, most used first"
//! - "splits the server at the first underscore after the prefix, as omp does"
//! - "returns undefined for names that are not MCP tools"

mod scan;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::Path;

use pa_protocol::messages::{AgentSkillInfo, AgentToolInfo, AgentToolInfoSource, AgentToolUsage};

use crate::company::store::FileStore;
use scan::{ScanState, js_compare, ranked_usage, scan_lines};

/// Bytes read from the start of a transcript: the session header and early settings.
pub const OMP_HEAD_BYTES: usize = 64 * 1024;
/// Bytes read from the end of a transcript: the recent part that usage counts cover.
pub const OMP_TAIL_BYTES: usize = 4 * 1024 * 1024;
/// Most tools `tool_usage` lists.
pub const OMP_TOOL_USAGE_LIMIT: usize = 50;

const MCP_PREFIX: &str = "mcp__";

/// What an omp session transcript says about its agent, from a bounded read.
#[derive(Debug, Clone, PartialEq)]
pub struct OmpTranscriptSummary {
    /// The transcript path as it was asked for.
    pub session_file: String,
    /// Working directory recorded in the session header.
    pub session_cwd: Option<String>,
    /// `provider/model` of the most recent model in use.
    pub model: Option<String>,
    /// Most recent thinking level, as omp names it (for example `high`).
    pub thinking: Option<String>,
    /// Tools declared to the model, including deferred ones, as of the latest request.
    pub declared_tools: Vec<String>,
    /// Tools active on the latest request.
    pub active_tools: Vec<String>,
    /// Tool calls in the counted window, most used first, at most [`OMP_TOOL_USAGE_LIMIT`].
    pub tool_usage: Vec<AgentToolUsage>,
    /// Skills loaded with a `read` of `skill://<name>` in the counted window, first use first.
    pub skills_read: Vec<String>,
    /// True when the transcript was longer than head + tail; usage then covers only the tail.
    pub truncated: bool,
}

/// The board-facing fields a transcript supplies to an `AgentInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct OmpAgentFields {
    /// Model, when the transcript names one.
    pub model: Option<String>,
    /// Thinking level, when the transcript names one.
    pub thinking: Option<String>,
    /// The transcript path.
    pub session_file: String,
    /// Tools with their MCP server and active flag, sorted by name.
    pub tools: Vec<AgentToolInfo>,
    /// Skills the session read.
    pub skills: Vec<AgentSkillInfo>,
    /// Tool usage counts.
    pub tool_usage: Vec<AgentToolUsage>,
}

/// An MCP tool name split into its server and tool (`mcp__<server>_<tool>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpToolName<'a> {
    /// The server name, up to the first underscore after the prefix.
    pub server: &'a str,
    /// The rest.
    pub tool: &'a str,
}

/// Why a transcript could not be read; the texts are Node's.
#[derive(Debug)]
pub enum TranscriptError {
    /// Not an absolute path to a `.jsonl` file.
    InvalidPath,
    /// The path exists but is not a regular file.
    NotAFile,
    /// The file could not be opened or read.
    Io(io::Error),
}

impl fmt::Display for TranscriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath => f.write_str("Đường dẫn transcript omp không hợp lệ."),
            Self::NotAFile => f.write_str("Transcript omp không phải là tệp."),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for TranscriptError {}

impl From<io::Error> for TranscriptError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Keeps the bytes up to the last line feed; a trailing fragment cannot be parsed.
fn drop_partial_last_line(chunk: &[u8]) -> &[u8] {
    chunk
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(&[], |last| &chunk[..last])
}

/// Keeps the bytes after the first line feed; a leading fragment is the tail of an earlier line.
fn drop_partial_first_line(chunk: &[u8]) -> &[u8] {
    chunk
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(&[], |first| &chunk[first + 1..])
}

fn summarize(session_file: &str, state: ScanState, truncated: bool) -> OmpTranscriptSummary {
    let (declared_tools, active_tools) = state.controls.unwrap_or_default();
    OmpTranscriptSummary {
        session_file: session_file.to_owned(),
        session_cwd: state.session_cwd,
        model: state.model,
        thinking: state.thinking,
        declared_tools,
        active_tools,
        tool_usage: ranked_usage(state.counts, OMP_TOOL_USAGE_LIMIT),
        skills_read: state.skills,
        truncated,
    }
}

/// Reads an omp session transcript without loading all of it. Files up to head + tail bytes are
/// read whole. Longer files contribute their first [`OMP_HEAD_BYTES`] for the session header and
/// earliest settings, and their last [`OMP_TAIL_BYTES`] for usage. Only complete lines are used, and
/// a half-written last line (omp still running) is skipped.
///
/// # Errors
/// [`TranscriptError::InvalidPath`] for a path that is not an absolute `.jsonl` path,
/// [`TranscriptError::NotAFile`] for one that is not a regular file, [`TranscriptError::Io`] for a read
/// failure.
pub fn read_omp_transcript(
    fs: &impl FileStore,
    session_file: &Path,
) -> Result<OmpTranscriptSummary, TranscriptError> {
    let absolute = session_file.is_absolute() || session_file.has_root();
    let jsonl = session_file
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"));
    if !absolute || !jsonl {
        return Err(TranscriptError::InvalidPath);
    }
    let size = fs.len(session_file)?;
    if !fs.is_file(session_file) {
        return Err(TranscriptError::NotAFile);
    }
    let name = session_file.to_string_lossy();
    let mut state = ScanState::default();
    let window = (OMP_HEAD_BYTES + OMP_TAIL_BYTES) as u64;
    if size <= window {
        let whole = fs.read_range(session_file, 0, usize::try_from(size).unwrap_or(usize::MAX))?;
        scan_lines(&whole, &mut state, true);
        return Ok(summarize(&name, state, false));
    }
    let head = fs.read_range(session_file, 0, OMP_HEAD_BYTES)?;
    scan_lines(drop_partial_last_line(&head), &mut state, false);
    let tail = fs.read_range(session_file, size - OMP_TAIL_BYTES as u64, OMP_TAIL_BYTES)?;
    scan_lines(drop_partial_first_line(&tail), &mut state, true);
    Ok(summarize(&name, state, true))
}

/// Splits an MCP tool name `mcp__<server>_<tool>` the way omp itself does: the server name ends at
/// the first underscore after the prefix. `None` for other names.
#[must_use]
pub fn parse_mcp_tool_name(name: &str) -> Option<McpToolName<'_>> {
    let rest = name.strip_prefix(MCP_PREFIX)?;
    let cut = rest.find('_').filter(|cut| *cut > 0)?;
    Some(McpToolName {
        server: &rest[..cut],
        tool: &rest[cut + 1..],
    })
}

fn tool_info(name: &str, active: bool) -> AgentToolInfo {
    match parse_mcp_tool_name(name) {
        Some(mcp) => AgentToolInfo {
            name: name.to_owned(),
            source: AgentToolInfoSource::Mcp,
            mcp_server: Some(mcp.server.to_owned()),
            active,
        },
        // The transcript marks MCP tools by name only, so every other tool is reported as built-in.
        None => AgentToolInfo {
            name: name.to_owned(),
            source: AgentToolInfoSource::Builtin,
            mcp_server: None,
            active,
        },
    }
}

/// Board fields for a summary: model, thinking, tools with MCP servers, skills, and usage counts.
#[must_use]
pub fn omp_agent_fields(summary: &OmpTranscriptSummary) -> OmpAgentFields {
    let active: HashSet<&str> = summary.active_tools.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let mut names: Vec<&str> = summary
        .declared_tools
        .iter()
        .chain(&summary.active_tools)
        .chain(summary.tool_usage.iter().map(|usage| &usage.name))
        .map(String::as_str)
        .filter(|name| seen.insert(*name))
        .collect();
    names.sort_by(|left, right| js_compare(left, right));
    OmpAgentFields {
        model: summary.model.clone(),
        thinking: summary.thinking.clone(),
        session_file: summary.session_file.clone(),
        tools: names
            .into_iter()
            .map(|name| tool_info(name, active.contains(name)))
            .collect(),
        skills: summary
            .skills_read
            .iter()
            .map(|name| AgentSkillInfo {
                name: name.clone(),
                description: None,
                used: true,
            })
            .collect(),
        tool_usage: summary.tool_usage.clone(),
    }
}
