//! Claude Code runs (ports of `server/__tests__/workItemClaude.test.ts`).

use serde_json::json;

use super::fake::{Fake, Fixture, REPO};
use crate::work_items::ports::RunKind;

async fn open() -> Fixture {
    let fake = Fake::new();
    fake.d().repos = vec![REPO.to_owned()];
    Fixture::open_with(fake).await
}

#[tokio::test]
async fn claude_should_start_an_editing_run_in_the_item_worktree_and_review_a_clean_exit() {
    let f = open().await;
    let id = f
        .create(json!({"text": "Sửa form", "assignee": {"kind": "claude"}, "repo": REPO}))
        .await;
    assert_eq!(f.status(&id), "running");
    let run_id = f.fake.last_run(RunKind::Claude).expect("a claude run");
    let input = f.fake.d().runs[&run_id].input.clone();
    assert_eq!(
        input["cwd"],
        format!("{REPO}/.worktrees/squad-{}", &id[..8])
    );
    assert_eq!(input["mode"], "edit");
    assert_eq!(input["resume"], false);

    f.fake.update_run(&run_id, &json!({"started": true}));
    f.fake.update_run(
        &run_id,
        &json!({"state": "finished", "result": "Đã sửa form."}),
    );
    f.elapse(1000).await;
    assert_eq!(f.status(&id), "review");
    assert_eq!(f.item(&id)["result"], "Đã sửa form.");
}

/// TC-IO-05: a run reports many times a second; the folder's state, which is large, is built
/// and published once for all of them.
#[tokio::test]
async fn progress_reports_should_publish_once() {
    let f = open().await;
    let before = f.fake.d().published.len();
    for _ in 0..5 {
        f.svc.st().publish_run_progress();
    }
    assert_eq!(f.fake.d().published.len(), before);
    f.elapse(1000).await;
    assert_eq!(f.fake.d().published.len(), before + 1);
    f.svc.st().publish_run_progress();
    f.elapse(1000).await;
    assert_eq!(f.fake.d().published.len(), before + 2);
}
