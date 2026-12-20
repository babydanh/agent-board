//! Ports `server/__tests__/judgeModel.test.ts` (and pins `judgeSchema.ts`).

use pa_protocol::messages::WorkItemJudgeVerdict;

use super::judge::{
    EVIDENCE_REQUEST, JUDGE_FOLLOW_UP_MAX_CHARS, JUDGE_REPLY_MAX_CHARS, JUDGE_RESULT_MAX_CHARS,
    JudgeAction, JudgeInput, JudgeProgress, JudgeReply, build_judge_prompt, decide_judge_action,
    judge_reply_schema_json, not_met_reason, parse_judge_reply, reply_error,
};
use super::model::{JUDGE_MAX_FOLLOW_UPS, JUDGE_REASON_MAX_CHARS};

fn reply(verdict: WorkItemJudgeVerdict, reason: &str, follow_up: &str) -> JudgeReply {
    JudgeReply {
        verdict,
        reason: reason.to_owned(),
        follow_up: follow_up.to_owned(),
    }
}

// judgeModel.test.ts > parseJudgeReply > reads a pass reply and keeps an empty follow-up empty
#[test]
fn parse_reads_a_pass_reply_with_an_empty_follow_up() {
    assert_eq!(
        parse_judge_reply(r#"{"verdict":"pass","reason":"Đạt đủ.","followUp":""}"#),
        Ok(reply(WorkItemJudgeVerdict::Pass, "Đạt đủ.", ""))
    );
}

// judgeModel.test.ts > parseJudgeReply > accepts the reply when the model wraps it in a json fence
#[test]
fn parse_accepts_a_json_fence() {
    let raw = "```json\n{\"verdict\":\"fail\",\"reason\":\"Thiếu test.\",\"followUp\":\"Thêm test.\"}\n```";
    assert_eq!(
        parse_judge_reply(raw),
        Ok(reply(
            WorkItemJudgeVerdict::Fail,
            "Thiếu test.",
            "Thêm test."
        ))
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses text that is not JSON
#[test]
fn parse_refuses_text_that_is_not_json() {
    assert_eq!(
        parse_judge_reply("Đạt rồi"),
        Err(reply_error::NOT_JSON.to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses a JSON value that is not an object
#[test]
fn parse_refuses_a_value_that_is_not_an_object() {
    assert_eq!(
        parse_judge_reply("\"pass\""),
        Err(reply_error::SHAPE.to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses an unknown verdict and names it in the error
#[test]
fn parse_refuses_an_unknown_verdict_and_names_it() {
    assert_eq!(
        parse_judge_reply(r#"{"verdict":"maybe","reason":"x","followUp":"y"}"#),
        Err("Giám khảo trả verdict không hợp lệ: maybe.".to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses a reply with no verdict at all
#[test]
fn parse_refuses_a_reply_without_a_verdict() {
    assert_eq!(
        parse_judge_reply(r#"{"reason":"x","followUp":"y"}"#),
        Err("Giám khảo trả verdict không hợp lệ: không có.".to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses a missing or blank reason
#[test]
fn parse_refuses_a_missing_or_blank_reason() {
    assert_eq!(
        parse_judge_reply(r#"{"verdict":"pass","reason":"   ","followUp":""}"#),
        Err(reply_error::REASON_MISSING.to_owned())
    );
    assert_eq!(
        parse_judge_reply(r#"{"verdict":"pass","followUp":""}"#),
        Err(reply_error::REASON_MISSING.to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses a fail or need_evidence that names no follow-up
#[test]
fn parse_refuses_a_fail_without_a_follow_up() {
    assert_eq!(
        parse_judge_reply(r#"{"verdict":"fail","reason":"Hỏng.","followUp":" "}"#),
        Err(reply_error::FOLLOW_UP_MISSING.to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses a reply longer than the reply limit before it is parsed
#[test]
fn parse_refuses_an_oversize_reply() {
    let raw = format!(
        r#"{{"verdict":"pass","reason":"ok","followUp":"{}"}}"#,
        "x".repeat(JUDGE_REPLY_MAX_CHARS)
    );
    assert_eq!(
        parse_judge_reply(&raw),
        Err(reply_error::OVERSIZE.to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses a reason longer than the reason limit
#[test]
fn parse_refuses_a_reason_over_the_limit() {
    let reason = "r".repeat(JUDGE_REASON_MAX_CHARS + 1);
    let raw = format!(r#"{{"verdict":"pass","reason":"{reason}","followUp":""}}"#);
    assert_eq!(
        parse_judge_reply(&raw),
        Err(reply_error::REASON_LONG.to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > refuses a follow-up longer than the follow-up limit
#[test]
fn parse_refuses_a_follow_up_over_the_limit() {
    let follow_up = "x".repeat(JUDGE_FOLLOW_UP_MAX_CHARS + 1);
    let raw = format!(r#"{{"verdict":"fail","reason":"Hỏng.","followUp":"{follow_up}"}}"#);
    assert_eq!(
        parse_judge_reply(&raw),
        Err(reply_error::FOLLOW_UP_LONG.to_owned())
    );
}

// judgeModel.test.ts > parseJudgeReply > trims the reason and follow-up it keeps
#[test]
fn parse_trims_the_reason_and_follow_up() {
    assert_eq!(
        parse_judge_reply(r#"{"verdict":"fail","reason":"  Hỏng. ","followUp":"  Sửa đi.  "}"#),
        Ok(reply(WorkItemJudgeVerdict::Fail, "Hỏng.", "Sửa đi."))
    );
}

fn pass() -> JudgeReply {
    reply(WorkItemJudgeVerdict::Pass, "Đạt.", "")
}
fn fail() -> JudgeReply {
    reply(WorkItemJudgeVerdict::Fail, "Thiếu test.", "Thêm test.")
}
fn need_evidence() -> JudgeReply {
    reply(
        WorkItemJudgeVerdict::NeedEvidence,
        "Chưa có lệnh.",
        "Chạy lệnh test.",
    )
}
fn progress(follow_ups: i64, evidence_asked: bool) -> JudgeProgress {
    JudgeProgress {
        follow_ups,
        evidence_asked,
    }
}

// judgeModel.test.ts > decideJudgeAction > settles a pass without sending anything
#[test]
fn decide_settles_a_pass() {
    assert_eq!(
        decide_judge_action(&pass(), progress(0, false)),
        JudgeAction::Pass
    );
}

// judgeModel.test.ts > decideJudgeAction > sends the judge follow-up for a fail while follow-ups remain
#[test]
fn decide_sends_the_follow_up_for_a_fail() {
    assert_eq!(
        decide_judge_action(&fail(), progress(0, false)),
        JudgeAction::FollowUp {
            text: "Thêm test.".to_owned(),
            evidence_asked: false
        }
    );
}

// judgeModel.test.ts > decideJudgeAction > asks for evidence once on need_evidence and keeps the judge follow-up with it
#[test]
fn decide_asks_for_evidence_once() {
    assert_eq!(
        decide_judge_action(&need_evidence(), progress(0, false)),
        JudgeAction::FollowUp {
            text: format!("{EVIDENCE_REQUEST} Chạy lệnh test."),
            evidence_asked: true
        }
    );
}

// judgeModel.test.ts > decideJudgeAction > counts a second need_evidence as a fail and sends its follow-up
#[test]
fn decide_counts_a_second_need_evidence_as_a_fail() {
    assert_eq!(
        decide_judge_action(&need_evidence(), progress(1, true)),
        JudgeAction::FollowUp {
            text: "Chạy lệnh test.".to_owned(),
            evidence_asked: true
        }
    );
}

// judgeModel.test.ts > decideJudgeAction > moves to the user once the judge follow-ups are used up
#[test]
fn decide_moves_to_the_user_once_follow_ups_are_used_up() {
    assert_eq!(
        decide_judge_action(&fail(), progress(JUDGE_MAX_FOLLOW_UPS, false)),
        JudgeAction::NeedsInput {
            reason: not_met_reason("Thiếu test.")
        }
    );
}

// judgeModel.test.ts > decideJudgeAction > moves to the user on need_evidence once the follow-ups are used up
#[test]
fn decide_moves_to_the_user_on_need_evidence_once_used_up() {
    assert_eq!(
        decide_judge_action(&need_evidence(), progress(JUDGE_MAX_FOLLOW_UPS, true)),
        JudgeAction::NeedsInput {
            reason: not_met_reason("Chưa có lệnh.")
        }
    );
}

fn base(conflicts: &[String]) -> JudgeInput<'_> {
    JudgeInput {
        text: "Viết API đăng nhập",
        acceptance: Some("Có test cho đăng nhập"),
        agent: Some("worker"),
        role: Some("dev"),
        read_only: false,
        result: Some("exit 0"),
        conflicts,
        evidence_asked: false,
    }
}

// judgeModel.test.ts > buildJudgePrompt > requires code evidence for an item that edits code
#[test]
fn prompt_requires_code_evidence_for_an_editing_item() {
    assert!(build_judge_prompt(&base(&[])).contains("The result must show evidence"));
}

// judgeModel.test.ts > buildJudgePrompt > judges a read-only item on its report alone
#[test]
fn prompt_judges_a_read_only_item_on_its_report() {
    let prompt = build_judge_prompt(&JudgeInput {
        read_only: true,
        ..base(&[])
    });
    assert!(prompt.contains("Judge the report alone; no code evidence is needed."));
    assert!(!prompt.contains("The result must show evidence"));
}

// judgeModel.test.ts > buildJudgePrompt > names open conflicts and forbids a pass while one is open
#[test]
fn prompt_names_open_conflicts() {
    let conflicts = ["#3".to_owned(), "checkout chính".to_owned()];
    let prompt = build_judge_prompt(&base(&conflicts));
    assert!(prompt.contains("Open conflicts: #3, checkout chính."));
    assert!(prompt.contains("Do not answer pass while a conflict is open."));
}

// judgeModel.test.ts > buildJudgePrompt > says the worker was already asked for evidence once
#[test]
fn prompt_says_evidence_was_already_asked() {
    let prompt = build_judge_prompt(&JudgeInput {
        evidence_asked: true,
        ..base(&[])
    });
    assert!(prompt.contains("already asked for that evidence once"));
}

// judgeModel.test.ts > buildJudgePrompt > wraps the item text as data between BEGIN and END markers
#[test]
fn prompt_wraps_the_text_between_markers() {
    assert!(
        build_judge_prompt(&base(&[]))
            .contains("BEGIN work item\nViết API đăng nhập\nEND work item")
    );
}

// judgeModel.test.ts > buildJudgePrompt > clips a long result before it reaches the prompt
#[test]
fn prompt_clips_a_long_result() {
    let result = "r".repeat(JUDGE_RESULT_MAX_CHARS + 500);
    let prompt = build_judge_prompt(&JudgeInput {
        result: Some(&result),
        ..base(&[])
    });
    assert!(!prompt.contains(&"r".repeat(JUDGE_RESULT_MAX_CHARS + 1)));
}

// judgeModel.test.ts > buildJudgePrompt > states when the worker captured no result
#[test]
fn prompt_states_when_no_result_was_captured() {
    assert!(
        build_judge_prompt(&JudgeInput {
            result: None,
            ..base(&[])
        })
        .contains("(no result captured)")
    );
}

// judgeSchema.ts (no Node test): the schema text JSON.stringify(JUDGE_REPLY_SCHEMA) gives.
#[test]
fn schema_should_match_json_stringify_of_the_node_schema() {
    assert_eq!(
        judge_reply_schema_json(),
        concat!(
            r#"{"$schema":"http://json-schema.org/draft-07/schema#","type":"object","required":["verdict","reason","followUp"],"#,
            r#""properties":{"verdict":{"type":"string","enum":["pass","fail","need_evidence"],"description":"One of pass, fail or need_evidence."},"#,
            r#""reason":{"type":"string","pattern":"\\S","maxLength":2000,"description":"One short sentence."},"#,
            r#""followUp":{"type":"string","maxLength":1000,"description":"What the worker must do next. Empty only for a pass."}}}"#
        )
    );
}
