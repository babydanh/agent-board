//! Port of `core/src/squadCompleteness.ts` and `warningsOf` of `squadModel.ts`: advice on a plan's
//! rows (missing review, security review, done-when line, a subagent named on a herdr pane). Advice
//! only; it never blocks approval.

use std::collections::HashSet;
use std::hash::BuildHasher;

use pa_protocol::messages::{SquadDependency, SquadDependencyKind, SquadRow, WorkItemAssigneeKind};

use super::model::SquadCatalog;
use crate::company::work_items::js::js_trim;

/// Most warnings one plan reports; the rest are dropped.
pub const SQUAD_WARNINGS_MAX: usize = 20;
/// The omp agent a row runs under when it names none: the default worker.
pub const SQUAD_DEFAULT_AGENT: &str = "task";
/// Read-only review agent every code-changing row should be checked by.
const REVIEW_AGENT: &str = "reviewer";
/// Security review agent a risky row should be checked by.
const SECURITY_AGENT: &str = "security-reviewer";
/// Mechanical work that needs no review.
const EXEMPT_AGENT: &str = "sonic";

/// One row as the completeness check reads it.
#[derive(Debug, Clone, Copy)]
pub struct CompletenessRow<'a> {
    /// What the row or item asks for.
    pub text: &'a str,
    /// Its "done when" line, when it has one.
    pub acceptance: Option<&'a str>,
    /// The row's omp agent; `None` means the default worker.
    pub agent: Option<&'a str>,
    /// The lowercase code areas it edits.
    pub areas: &'a [String],
    /// The assignee kind of the row.
    pub assignee_kind: Option<WorkItemAssigneeKind>,
    /// What it waits for.
    pub depends_on: &'a [SquadDependency],
}

/// A risky topic: its label, the words (lowercase) it matches anywhere, and the whole words.
struct Topic {
    label: &'static str,
    words: &'static [&'static str],
    whole: &'static [&'static str],
}

/// The patterns of `RISK_TOPICS` (case-insensitive): a hint for the user, not a security analysis.
const RISK_TOPICS: [Topic; 6] = [
    Topic {
        label: "auth",
        words: &[
            "auth",
            "login",
            "đăng nhập",
            "mật khẩu",
            "password",
            "oauth",
        ],
        whole: &["sso"],
    },
    Topic {
        label: "token",
        words: &[
            "token",
            "jwt",
            "apikey",
            "api key",
            "api-key",
            "secret",
            "cookie",
            "khóa bí mật",
        ],
        whole: &[],
    },
    Topic {
        label: "SQL",
        words: &["query", "truy vấn", "database", "migration"],
        whole: &["sql"],
    },
    Topic {
        label: "đầu vào người dùng",
        words: &[
            "user input",
            "input",
            "form",
            "upload",
            "đầu vào",
            "biểu mẫu",
            "tải lên",
        ],
        whole: &[],
    },
    Topic {
        label: "đường dẫn file",
        words: &["file path", "đường dẫn", "path traversal"],
        whole: &[],
    },
    Topic {
        label: "shell",
        words: &["shell", "exec", "child_process", "spawn", "lệnh hệ thống"],
        whole: &[],
    },
];

/// Warnings for a plan, in row order, each naming its row as #n (1-based).
#[must_use]
pub fn plan_completeness<S: BuildHasher>(
    rows: &[CompletenessRow<'_>],
    read_only: &HashSet<&str, S>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let label = format!("#{}", index + 1);
        let agent = row.agent.unwrap_or(SQUAD_DEFAULT_AGENT);
        let changes_code = !read_only.contains(agent) && agent != EXEMPT_AGENT;
        if changes_code && !is_reviewed_by(rows, index, REVIEW_AGENT) {
            warnings.push(format!("Thiếu bước review cho {label}"));
        }
        if let Some(topic) = risk_topic(row)
            && !is_reviewed_by(rows, index, SECURITY_AGENT)
        {
            warnings.push(format!("Nên có review bảo mật cho {label} (đụng {topic})"));
        }
        if js_trim(row.acceptance.unwrap_or("")).is_empty() {
            warnings.push(format!("Thiếu tiêu chí nghiệm thu cho {label}"));
        }
        if row.assignee_kind == Some(WorkItemAssigneeKind::Herdr) && agent != SQUAD_DEFAULT_AGENT {
            warnings.push(format!("Agent herdr: subagent chỉ là gợi ý ({label})"));
        }
    }
    warnings.truncate(SQUAD_WARNINGS_MAX);
    warnings
}

/// The completeness notes of a plan's rows; an agent the catalog marks read-only changes no files.
#[must_use]
pub fn warnings_of(rows: &[SquadRow], catalog: &SquadCatalog) -> Vec<String> {
    let read_only: HashSet<&str> = catalog
        .agents
        .iter()
        .filter(|agent| agent.read_only)
        .map(|agent| agent.name.as_str())
        .collect();
    let rows: Vec<CompletenessRow<'_>> = rows
        .iter()
        .map(|row| CompletenessRow {
            text: &row.text,
            acceptance: row.acceptance.as_deref(),
            agent: row.agent.as_deref(),
            areas: row.areas.as_deref().unwrap_or_default(),
            assignee_kind: Some(row.assignee.kind),
            depends_on: &row.depends_on,
        })
        .collect();
    plan_completeness(&rows, &read_only)
}

/// Whether some row run by `agent` waits for the row at `index`.
fn is_reviewed_by(rows: &[CompletenessRow<'_>], index: usize, agent: &str) -> bool {
    rows.iter()
        .filter(|other| other.agent.unwrap_or(SQUAD_DEFAULT_AGENT) == agent)
        .any(|other| {
            other.depends_on.iter().any(|dep| {
                dep.kind == SquadDependencyKind::Row
                    && dep.row.and_then(|row| usize::try_from(row).ok()) == Some(index)
            })
        })
}

/// The first risky topic the row's text or areas mention.
fn risk_topic(row: &CompletenessRow<'_>) -> Option<&'static str> {
    let mut haystack = row.text.to_owned();
    for area in row.areas {
        haystack.push('\n');
        haystack.push_str(area);
    }
    let haystack = haystack.to_lowercase();
    RISK_TOPICS
        .iter()
        .find(|topic| {
            topic.words.iter().any(|word| haystack.contains(word))
                || topic.whole.iter().any(|word| has_word(&haystack, word))
        })
        .map(|topic| topic.label)
}

/// `\bword\b` of a JS regex: word characters are ASCII letters, digits and `_`.
fn has_word(haystack: &str, word: &str) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    haystack.match_indices(word).any(|(start, _)| {
        let before = haystack[..start].chars().next_back();
        let after = haystack[start + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}
