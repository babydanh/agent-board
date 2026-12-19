//! The board's view of one agent for `info` (`composeAgentInfo` of `herdrLink.ts`).

use pa_protocol::messages::{AgentInfo, AgentInfoCollectedFrom};

use super::transcript::{OMP_TAIL_BYTES, TranscriptSummary, omp_agent_fields};

pub(crate) const NOTE_NOT_OMP: &str =
    "Agent này không chạy omp, nên chỉ có thư mục làm việc từ herdr.";
pub(crate) const NOTE_NO_SESSION_PATH: &str =
    "omp chưa báo đường dẫn transcript, nên chỉ có thông tin từ herdr.";
pub(crate) const NOTE_NO_TRANSCRIPT: &str =
    "Không đọc được transcript của omp, nên chỉ có thông tin từ herdr.";
pub(crate) const NOTE_TRANSCRIPT_SLOW: &str =
    "Đọc transcript của omp quá lâu, nên chỉ có thông tin từ herdr.";

/// A transcript read yields its summary, or the note that explains why herdr facts stand alone.
pub(crate) enum TranscriptRead {
    Summary(TranscriptSummary),
    Note(&'static str),
}

/// Facts gathered for `info`; any may be missing.
pub(crate) struct AgentInfoFacts {
    pub(crate) roster_cwd: Option<String>,
    pub(crate) foreground_cwd: Option<String>,
    pub(crate) read: TranscriptRead,
    pub(crate) collected_at: String,
}

/// One spelling per directory: slash style, trailing separators and drive-letter case do not matter.
fn comparable_path(value: &str) -> String {
    let unified = value.replace('\\', "/");
    let unified = unified.trim_end_matches('/');
    let bytes = unified.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        unified.to_lowercase()
    } else {
        unified.to_owned()
    }
}

/// `cwd` is where the agent's process runs now; `launchCwd` is where herdr started it, when different.
pub(crate) fn compose_agent_info(facts: AgentInfoFacts) -> AgentInfo {
    let cwd = facts.foreground_cwd.or_else(|| facts.roster_cwd.clone());
    let launch_cwd = match (&facts.roster_cwd, &cwd) {
        (Some(roster), Some(cwd)) if comparable_path(roster) != comparable_path(cwd) => {
            Some(roster.clone())
        }
        _ => None,
    };
    let mut info = AgentInfo {
        cwd,
        launch_cwd,
        model: None,
        thinking: None,
        session_file: None,
        tools: None,
        skills: None,
        tool_usage: None,
        collected_from: AgentInfoCollectedFrom::Herdr,
        collected_at: facts.collected_at,
        note: None,
    };
    match facts.read {
        TranscriptRead::Note(note) => info.note = Some(note.to_owned()),
        TranscriptRead::Summary(summary) => {
            let fields = omp_agent_fields(&summary);
            info.model = fields.model;
            info.thinking = fields.thinking;
            info.session_file = Some(fields.session_file);
            info.tools = Some(fields.tools);
            info.skills = Some(fields.skills);
            info.tool_usage = Some(fields.tool_usage);
            info.collected_from = AgentInfoCollectedFrom::Transcript;
            if summary.truncated {
                info.note = Some(format!(
                    "Phiên quá dài: số lần dùng công cụ và kỹ năng chỉ tính {} MB cuối của transcript.",
                    OMP_TAIL_BYTES / (1024 * 1024)
                ));
            }
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(roster: &str, foreground: Option<&str>) -> AgentInfoFacts {
        AgentInfoFacts {
            roster_cwd: Some(roster.to_owned()),
            foreground_cwd: foreground.map(str::to_owned),
            read: TranscriptRead::Note(NOTE_NOT_OMP),
            collected_at: "t".to_owned(),
        }
    }

    #[test]
    fn the_same_directory_spelled_differently_should_have_no_launch_cwd() {
        let info = compose_agent_info(facts("V:\\repo", Some("v:\\repo\\")));
        assert_eq!(info.cwd.as_deref(), Some("v:\\repo\\"));
        assert_eq!(info.launch_cwd, None);
    }

    #[test]
    fn a_moved_agent_should_report_where_it_was_launched() {
        let info = compose_agent_info(facts("V:\\repo", Some("V:\\repo\\sub")));
        assert_eq!(info.launch_cwd.as_deref(), Some("V:\\repo"));
    }
}
