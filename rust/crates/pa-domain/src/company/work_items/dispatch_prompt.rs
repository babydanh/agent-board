//! Port of `server/src/company/workItems/dispatchPrompt.ts` (tests:
//! `server/__tests__/dispatchPrompt.test.ts`, ported in `dispatch_prompt_tests.rs`): the prompt an
//! agent receives for one work item — the item's text, a line naming the subagent when one is
//! chosen, the safe-work block, the unattended block, and the acceptance line last. Pure.

use super::graph::compose_prompt;
use super::js::js_trim;

/// The safe-work block for an agent that may edit files. Vietnamese, as the board's agents read it.
pub const SAFE_WORK_BLOCK: &str = "Luật làm việc: làm trên worktree hoặc nhánh riêng theo luật của repo, không push thẳng lên main. Khi xong, báo lại danh sách file đã sửa, các lệnh đã chạy và mã thoát của từng lệnh.";

/// The safe-work block for a read-only agent: it reports what it read, and edits nothing.
pub const SAFE_READ_ONLY_BLOCK: &str = "Việc này chỉ đọc: không sửa file, không push thẳng lên main. Khi xong, báo lại kết quả kèm bằng chứng: các file:dòng đã xem, các lệnh đã chạy và mã thoát của từng lệnh.";

/// Every item runs unattended: the user is not watching the agent, and a question stops the item
/// until someone answers. The judge reads the report, so the report has to carry the evidence.
pub const UNATTENDED_BLOCK: &str = "Việc này do Đội giao và chạy không có người trực: không hỏi lại người dùng, không đưa lựa chọn A/B, không dùng tool hỏi (ask), không mở plan chờ duyệt. Người dùng đã duyệt việc này rồi: làm trọn từ đầu tới cuối cho tới khi đạt yêu cầu và có test chứng minh. Luật repo bảo dừng sau bước đề xuất (OpenSpec propose, plan) thì coi như đã được duyệt: đề xuất xong làm tiếp luôn, không dừng chờ. Thiếu thông tin thì tự tra trong code; chỗ phải quyết thì chọn hướng an toàn, làm tiếp và ghi rõ giả định trong báo cáo. Việc không đảo ngược được (push hay gộp vào main, deploy, xoá dữ liệu, đụng secret) thì không tự làm: ghi vào báo cáo để người dùng quyết.";

/// The default worker. Naming it adds no subagent line.
pub const DEFAULT_AGENT: &str = "task";

/// Which engine runs the item; its subagent line names the engine's own way to run a role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptEngine {
    /// omp, whose task tool runs a subagent.
    Omp,
    /// Claude Code, with its own agents.
    Claude,
    /// Any other agent (agy, an unknown pane): it just takes the role.
    Other,
}

/// What a prompt is composed from. `agent` `None` means the default worker; `engine` `None` means omp.
#[derive(Debug, Clone, Copy, Default)]
pub struct DispatchPromptParts<'a> {
    /// The item's text.
    pub text: &'a str,
    /// The "done when" line, if any.
    pub acceptance: Option<&'a str>,
    /// The subagent the item runs under.
    pub agent: Option<&'a str>,
    /// Whether the agent is read-only.
    pub read_only: bool,
    /// The engine that runs the item.
    pub engine: Option<PromptEngine>,
}

/// Claude Code's name for an omp agent (omp's read-only `scout` is Claude's `Explore`).
fn claude_agent_for(agent: &str) -> &str {
    if agent == "scout" { "Explore" } else { agent }
}

/// Composes the prompt for one work item. Order: text, the subagent line (only for an agent other
/// than the default), the safe-work block, the unattended block, then "Xong khi: …" last.
#[must_use]
pub fn compose_dispatch_prompt(parts: &DispatchPromptParts<'_>) -> String {
    let mut sections = vec![js_trim(parts.text).to_owned()];
    if let Some(agent) = parts
        .agent
        .filter(|agent| !agent.is_empty() && *agent != DEFAULT_AGENT)
    {
        sections.push(match parts.engine {
            Some(PromptEngine::Claude) => format!(
                "Làm việc này bằng subagent `{}` của Claude Code (vai trò {agent}), rồi tổng hợp kết quả và báo lại.",
                claude_agent_for(agent)
            ),
            Some(PromptEngine::Other) => {
                format!("Làm việc này theo vai trò `{agent}`, rồi tổng hợp kết quả và báo lại.")
            }
            Some(PromptEngine::Omp) | None => format!(
                "Làm việc này bằng subagent omp `{agent}` (tool task, agent: {agent}), rồi tổng hợp kết quả và báo lại."
            ),
        });
    }
    let safe = if parts.read_only {
        SAFE_READ_ONLY_BLOCK
    } else {
        SAFE_WORK_BLOCK
    };
    sections.push(safe.to_owned());
    sections.push(UNATTENDED_BLOCK.to_owned());
    compose_prompt(&sections.join("\n\n"), parts.acceptance)
}
