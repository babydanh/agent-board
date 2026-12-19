//! Ports `server/__tests__/workItemDelivery.test.ts`, the pure parts. Node's `probeDelivery` tests
//! run real git in a temp repo; here the same scenarios drive the probe's command plan with a fake
//! runner that answers as git did in each scenario (spawning git is the service's).

use pa_protocol::messages::{WorkItemDeliveryStage, WorkItemWorktree};
use serde_json::json;

use super::delivery::{
    DeliveryFacts, DeliveryProbeOutcome, ProbeDelivery, delivery_stage, parse_delivery,
    same_delivery, to_delivery,
};
use super::worktree::{CommandResult, Step};

const REPO: &str = "/tmp/delivery-1";
const WT: &str = "/tmp/delivery-1/wt";

fn result(code: i32, stdout: &str) -> CommandResult {
    CommandResult {
        code,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

/// What git answers in one scenario.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per git fact the fake answers"
)]
struct Git {
    branch_exists: bool,
    ahead: &'static str,
    staging: bool,
    status: CommandResult,
    main_has_content: bool,
    staging_has_content: bool,
}

fn probe(git: &Git, branch: &str) -> (DeliveryProbeOutcome, Vec<String>) {
    let worktree = WorkItemWorktree {
        path: WT.to_owned(),
        branch: branch.to_owned(),
    };
    let mut machine = ProbeDelivery::new(REPO, &worktree, true);
    let mut calls = Vec::new();
    let mut last: Option<CommandResult> = None;
    loop {
        match machine.step(last.as_ref()) {
            Step::Run(plan) => {
                assert_eq!(plan.file, "git");
                let line = plan.args.join(" ");
                calls.push(format!("{} @ {}", line, plan.cwd));
                last = Some(answer(git, &line, branch));
            }
            Step::Done(outcome) => return (outcome, calls),
        }
    }
}

fn answer(git: &Git, line: &str, branch: &str) -> CommandResult {
    match line {
        l if l == format!("rev-parse --verify --quiet refs/heads/{branch}") => {
            result(i32::from(!git.branch_exists), "abc\n")
        }
        "rev-parse --verify --quiet refs/remotes/origin/main" => result(0, "abc\n"),
        "rev-parse --verify --quiet refs/remotes/origin/staging" => {
            result(i32::from(!git.staging), "")
        }
        l if l.starts_with("rev-list --count") => result(0, git.ahead),
        "status --porcelain" => git.status.clone(),
        "rev-parse origin/main^{tree}" => result(0, "tree-main\n"),
        "rev-parse origin/staging^{tree}" => result(0, "tree-staging\n"),
        l if l.starts_with("merge-tree --write-tree origin/main") => result(
            0,
            if git.main_has_content {
                "tree-main\n"
            } else {
                "tree-other\n"
            },
        ),
        l if l.starts_with("merge-tree --write-tree origin/staging") => result(
            0,
            if git.staging_has_content {
                "tree-staging\n"
            } else {
                "tree-other\n"
            },
        ),
        other => panic!("unexpected git {other}"),
    }
}

fn committed() -> Git {
    Git {
        branch_exists: true,
        ahead: "2\n",
        staging: true,
        status: result(0, ""),
        main_has_content: false,
        staging_has_content: false,
    }
}

fn facts_of(outcome: DeliveryProbeOutcome) -> DeliveryFacts {
    match outcome {
        DeliveryProbeOutcome::Facts(facts) => facts,
        other => panic!("expected facts, got {other:?}"),
    }
}

// workItemDelivery.test.ts > probeDelivery > reads a committed branch as not yet on staging, then as in main after a squash merge
#[test]
fn probe_reads_branch_then_staging_then_main() {
    let (before, calls) = probe(&committed(), "squad-1");
    let before = facts_of(before);
    assert_eq!(
        (
            before.dirty_files,
            before.commits_ahead,
            before.in_main,
            before.in_staging
        ),
        (0, 2, false, Some(false))
    );
    assert_eq!(
        to_delivery(&before, "t").stage,
        WorkItemDeliveryStage::Branch
    );
    assert_eq!(
        calls,
        [
            format!("rev-parse --verify --quiet refs/heads/squad-1 @ {REPO}"),
            format!("rev-parse --verify --quiet refs/remotes/origin/main @ {REPO}"),
            format!("rev-list --count origin/main..squad-1 @ {REPO}"),
            format!("rev-parse --verify --quiet refs/remotes/origin/staging @ {REPO}"),
            format!("status --porcelain @ {WT}"),
            format!("rev-parse origin/main^{{tree}} @ {REPO}"),
            format!("merge-tree --write-tree origin/main squad-1 @ {REPO}"),
            format!("rev-parse origin/staging^{{tree}} @ {REPO}"),
            format!("merge-tree --write-tree origin/staging squad-1 @ {REPO}"),
        ]
    );

    let staged = facts_of(
        probe(
            &Git {
                staging_has_content: true,
                ..committed()
            },
            "squad-1",
        )
        .0,
    );
    assert_eq!(
        to_delivery(&staged, "t").stage,
        WorkItemDeliveryStage::Staging
    );

    let landed = facts_of(
        probe(
            &Git {
                staging_has_content: true,
                main_has_content: true,
                ..committed()
            },
            "squad-1",
        )
        .0,
    );
    assert_eq!((landed.commits_ahead, landed.in_main), (2, true));
    assert_eq!(to_delivery(&landed, "t").stage, WorkItemDeliveryStage::Main);
}

// ... > puts uncommitted work first, and reads a repo without staging as having none
#[test]
fn probe_puts_uncommitted_work_first_and_reads_no_staging() {
    let git = Git {
        staging: false,
        status: result(0, " M b.txt\n?? .ripwire_quality_baseline\n"),
        ..committed()
    };
    let facts = facts_of(probe(&git, "squad-1").0);
    let delivery = to_delivery(&facts, "t");
    assert_eq!((facts.dirty_files, facts.in_staging), (1, None));
    assert_eq!(delivery.stage, WorkItemDeliveryStage::Uncommitted);
    assert!(delivery.next_step.contains("Còn 1 file chưa commit"));
}

// ... > has nothing to say for a branch that no longer exists
#[test]
fn probe_says_nothing_for_a_gone_branch() {
    let (outcome, calls) = probe(
        &Git {
            branch_exists: false,
            ..committed()
        },
        "gone",
    );
    assert_eq!(outcome, DeliveryProbeOutcome::Gone);
    assert_eq!(calls.len(), 1);
}

// ... > reads nothing, rather than a clean worktree, when git status fails
#[test]
fn probe_reads_nothing_when_status_fails() {
    let git = Git {
        status: CommandResult {
            code: 128,
            stdout: String::new(),
            stderr: "fatal: index.lock".to_owned(),
        },
        ..committed()
    };
    assert_eq!(probe(&git, "squad-1").0, DeliveryProbeOutcome::Unknown);
}

// Extra (no Node test): a count git cannot give reads as unknown too.
#[test]
fn probe_reads_nothing_when_the_count_is_not_a_number() {
    assert_eq!(
        probe(
            &Git {
                ahead: "fatal\n",
                ..committed()
            },
            "squad-1"
        )
        .0,
        DeliveryProbeOutcome::Unknown
    );
}

fn base(dirty_files: i64, in_main: bool, in_staging: Option<bool>) -> DeliveryFacts {
    DeliveryFacts {
        branch: "squad-1".to_owned(),
        worktree_path: Some("D:/w/squad-1".to_owned()),
        commits_ahead: 2,
        dirty_files,
        in_main,
        in_staging,
    }
}

// workItemDelivery.test.ts > deliveryNextStep > keeps what already landed in view while files are uncommitted
#[test]
fn next_step_keeps_what_landed_in_view() {
    let staged = to_delivery(&base(3, false, Some(true)), "t");
    let landed = to_delivery(&base(1, true, Some(true)), "t");
    assert_eq!(staged.stage, WorkItemDeliveryStage::Uncommitted);
    assert!(staged.next_step.contains("đã lên staging"));
    assert!(staged.next_step.contains("chạy lại staging-sync"));
    assert!(landed.next_step.contains("đã có trong origin/main"));
}

// ... > names the runnable staging-sync command with the worktree and branch
#[test]
fn next_step_names_the_staging_sync_command() {
    let step = to_delivery(&base(0, false, Some(false)), "t").next_step;
    assert!(step.contains("staging-sync.py D:/w/squad-1 --branch squad-1"));
}

// Extra (no Node test): stages and the stored value round trip.
#[test]
fn stage_order_and_stored_value_round_trip() {
    assert_eq!(
        delivery_stage(&DeliveryFacts {
            commits_ahead: 0,
            ..base(0, false, None)
        }),
        WorkItemDeliveryStage::NoCommits
    );
    let delivery = to_delivery(&base(0, false, None), "2026-05-01T08:00:00.000Z");
    let value = serde_json::to_value(&delivery).unwrap();
    assert_eq!(parse_delivery(&value).as_ref(), Some(&delivery));
    assert!(same_delivery(
        Some(&delivery),
        parse_delivery(&value).as_ref()
    ));
    assert!(same_delivery(None, None));
    assert!(!same_delivery(Some(&delivery), None));
    let mut missing_staging = value.clone();
    missing_staging.as_object_mut().unwrap().remove("inStaging");
    assert_eq!(parse_delivery(&missing_staging), None);
    let long = json!({ "checkedAt": "t", "branch": "b", "stage": "main", "dirtyFiles": 0, "commitsAhead": 0, "inStaging": null, "inMain": true, "nextStep": "x".repeat(700) });
    assert_eq!(parse_delivery(&long).map(|d| d.next_step.len()), Some(600));
}
