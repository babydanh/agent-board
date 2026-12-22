//! Ports `server/__tests__/dispatchPrompt.test.ts`.

use super::dispatch_prompt::{
    DispatchPromptParts, PromptEngine, SAFE_READ_ONLY_BLOCK, SAFE_WORK_BLOCK, UNATTENDED_BLOCK,
    compose_dispatch_prompt,
};

fn parts(text: &str) -> DispatchPromptParts<'_> {
    DispatchPromptParts {
        text,
        ..DispatchPromptParts::default()
    }
}

fn index_of(haystack: &str, needle: &str) -> usize {
    haystack.find(needle).unwrap()
}

// dispatchPrompt.test.ts > composes the text, the safe-work block and the unattended block, with no acceptance line
#[test]
fn composes_text_safe_work_and_unattended_blocks() {
    assert_eq!(
        compose_dispatch_prompt(&parts("Sửa lỗi đăng nhập")),
        format!("Sửa lỗi đăng nhập\n\n{SAFE_WORK_BLOCK}\n\n{UNATTENDED_BLOCK}")
    );
}

// dispatchPrompt.test.ts > trims the text before composing
#[test]
fn trims_the_text_before_composing() {
    assert!(compose_dispatch_prompt(&parts("  Sửa lỗi  ")).starts_with("Sửa lỗi\n\n"));
}

// dispatchPrompt.test.ts > puts the acceptance line last, after the safe-work block
#[test]
fn puts_the_acceptance_line_last() {
    let prompt = compose_dispatch_prompt(&DispatchPromptParts {
        acceptance: Some("npm test xanh"),
        ..parts("Thêm trang cài đặt")
    });
    assert!(prompt.ends_with("Xong khi: npm test xanh"));
    assert!(index_of(&prompt, SAFE_WORK_BLOCK) < index_of(&prompt, "Xong khi:"));
}

// dispatchPrompt.test.ts > adds no subagent line for the default worker
#[test]
fn adds_no_subagent_line_for_the_default_worker() {
    let prompt = compose_dispatch_prompt(&DispatchPromptParts {
        agent: Some("task"),
        ..parts("Việc")
    });
    assert!(!prompt.contains("subagent omp"));
}

// dispatchPrompt.test.ts > names the subagent when one other than the default is chosen
#[test]
fn names_a_subagent_other_than_the_default() {
    let prompt = compose_dispatch_prompt(&DispatchPromptParts {
        agent: Some("scout"),
        ..parts("Việc")
    });
    assert!(prompt.contains("subagent omp `scout` (tool task, agent: scout)"));
    assert!(index_of(&prompt, "subagent omp") < index_of(&prompt, SAFE_WORK_BLOCK));
}

// dispatchPrompt.test.ts > uses the read-only block, and no edit block, for a read-only agent
#[test]
fn uses_the_read_only_block_for_a_read_only_agent() {
    let prompt = compose_dispatch_prompt(&DispatchPromptParts {
        agent: Some("scout"),
        read_only: true,
        ..parts("Xem code")
    });
    assert!(prompt.contains("tool task, agent: scout"));
    assert!(prompt.contains(SAFE_READ_ONLY_BLOCK));
    assert!(!prompt.contains(SAFE_WORK_BLOCK));
}

// dispatchPrompt.test.ts > tells every agent, read-only or not, to work without asking, before the acceptance line
#[test]
fn tells_every_agent_to_work_unattended_before_the_acceptance_line() {
    for read_only in [true, false] {
        let prompt = compose_dispatch_prompt(&DispatchPromptParts {
            acceptance: Some("có báo cáo"),
            read_only,
            ..parts("Việc")
        });
        assert!(prompt.contains(UNATTENDED_BLOCK));
        assert!(index_of(&prompt, UNATTENDED_BLOCK) < index_of(&prompt, "Xong khi:"));
    }
}

// Extra (no Node test): the Claude and other-engine subagent lines.
#[test]
fn words_the_subagent_line_per_engine() {
    let claude = compose_dispatch_prompt(&DispatchPromptParts {
        agent: Some("scout"),
        engine: Some(PromptEngine::Claude),
        ..parts("Việc")
    });
    assert!(claude.contains("subagent `Explore` của Claude Code (vai trò scout)"));
    let other = compose_dispatch_prompt(&DispatchPromptParts {
        agent: Some("reviewer"),
        engine: Some(PromptEngine::Other),
        ..parts("Việc")
    });
    assert!(
        other.contains("Làm việc này theo vai trò `reviewer`, rồi tổng hợp kết quả và báo lại.")
    );
}
