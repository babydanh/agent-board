//! The judge flow (ports of `server/__tests__/workItemJudgeFlow.test.ts`).

use serde_json::json;

use super::fake::Fixture;

const WORKER: &str = "s-worker";

async fn open() -> Fixture {
    let f = Fixture::open().await;
    f.fake.add_session(WORKER, "idle", "worker", None);
    f
}

fn set_session(f: &Fixture, status: &str) {
    if let Some(session) = f
        .fake
        .d()
        .sessions
        .iter_mut()
        .find(|session| session.id == WORKER)
    {
        status.clone_into(&mut session.status);
    }
}

/// One worker turn: busy, then idle again, so the item reaches review and is judged.
async fn finish_worker_turn(f: &Fixture) {
    set_session(f, "busy");
    f.settle().await;
    set_session(f, "idle");
    f.settle().await;
}

fn verdict(verdict: &str, reason: &str) -> String {
    json!({"verdict": verdict, "reason": reason, "followUp": ""}).to_string()
}

#[tokio::test]
async fn judge_should_pass_a_reviewed_item_on_a_pass_verdict() {
    let f = open().await;
    let id = f.create(json!({"text": "Sửa lỗi đăng nhập", "assignee": {"kind": "session", "sessionId": WORKER}})).await;
    finish_worker_turn(&f).await;
    assert_eq!(f.status(&id), "review");
    let prompts = f.fake.judge_prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("Sửa lỗi đăng nhập"));

    assert!(
        f.fake
            .answer_judge(Ok(&verdict("pass", "Đã có bằng chứng")))
    );
    f.svc.quiet().await;
    f.settle().await;
    assert_eq!(f.status(&id), "done");
    assert_eq!(f.item(&id)["judge"]["verdict"], "pass");
    assert!(
        f.history(&id)
            .contains(&"Giám khảo: đạt — Đã có bằng chứng".to_owned())
    );
    assert_eq!(
        f.fake.d().settled.last().map(|item| item["status"].clone()),
        Some(json!("done"))
    );
    assert_eq!(f.fake.d().submits.len(), 1);
}

#[tokio::test]
async fn judge_should_keep_the_item_in_review_when_the_port_rejects_and_judge_again_on_request() {
    let f = open().await;
    let id = f
        .create(json!({"text": "Dọn mã", "assignee": {"kind": "session", "sessionId": WORKER}}))
        .await;
    finish_worker_turn(&f).await;
    assert!(f.fake.answer_judge(Err("omp không phản hồi")));
    f.svc.quiet().await;
    assert_eq!(f.status(&id), "review");
    assert_eq!(f.item(&id)["judge"]["status"], "error");
    assert!(
        f.history(&id)
            .contains(&"Giám khảo lỗi: omp không phản hồi".to_owned())
    );

    f.ok("judgeAgain", json!({"id": id})).await;
    assert_eq!(f.fake.judge_prompts().len(), 2);
    assert_eq!(f.item(&id)["judge"]["status"], "running");
    assert!(f.fake.answer_judge(Ok(&verdict("pass", "Đã dọn xong"))));
    f.svc.quiet().await;
    f.settle().await;
    assert_eq!(f.status(&id), "done");
}
