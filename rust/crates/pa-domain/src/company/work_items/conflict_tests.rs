//! Ports `server/__tests__/conflictModel.test.ts`.

use pa_protocol::messages::{
    LedgerOverlapConflict, LedgerOverlapMain, LedgerOverlapPair, LedgerOverlapScan,
};
use serde_json::json;

use super::conflict::{ConflictCheckout, ConflictReport, conflicts_for, describe_conflicts};

const A: &str = "/repo/.worktrees/squad-a";
const B: &str = "/repo/.worktrees/squad-b";

fn hunk() -> LedgerOverlapConflict {
    serde_json::from_value(json!({ "file": "src/app.ts", "hunks": [] })).unwrap()
}

fn pair(a: &str, b: &str, conflicts: Vec<LedgerOverlapConflict>) -> LedgerOverlapPair {
    LedgerOverlapPair {
        a: a.to_owned(),
        b: b.to_owned(),
        a_label: "lane a".to_owned(),
        b_label: "lane b".to_owned(),
        conflicts,
        auto: vec![],
    }
}

fn main_lane(lane: &str, conflicts: Vec<LedgerOverlapConflict>) -> LedgerOverlapMain {
    LedgerOverlapMain {
        lane: lane.to_owned(),
        label: "main".to_owned(),
        conflicts,
    }
}

fn scan(pairs: Vec<LedgerOverlapPair>, main: Vec<LedgerOverlapMain>) -> LedgerOverlapScan {
    serde_json::from_value(json!({
        "repo": "/repo", "state": "done", "startedAt": null, "finishedAt": null, "base": null,
        "lanes": 2, "pairs": serde_json::to_value(pairs).unwrap(),
        "main": serde_json::to_value(main).unwrap(), "pending": [], "complete": true, "error": null
    }))
    .unwrap()
}

fn checkout(sequence: i64, path: &str) -> ConflictCheckout {
    ConflictCheckout {
        sequence,
        checkout: path.to_owned(),
    }
}

fn report(sequences: &[i64], main: bool) -> ConflictReport {
    ConflictReport {
        sequences: sequences.to_vec(),
        main,
    }
}

// conflictModel.test.ts > conflictsFor > links two items whose checkouts overlap, in both directions
#[test]
fn links_two_overlapping_items_both_ways() {
    let reports = conflicts_for(
        &[scan(vec![pair(A, B, vec![hunk()])], vec![])],
        &[checkout(1, A), checkout(2, B)],
    );
    assert_eq!(reports.get(&1), Some(&report(&[2], false)));
    assert_eq!(reports.get(&2), Some(&report(&[1], false)));
}

// conflictModel.test.ts > conflictsFor > ignores a pair that reports no conflicting hunks
#[test]
fn ignores_a_pair_without_conflicting_hunks() {
    assert_eq!(
        conflicts_for(
            &[scan(vec![pair(A, B, vec![])], vec![])],
            &[checkout(1, A), checkout(2, B)]
        )
        .len(),
        0
    );
}

// conflictModel.test.ts > conflictsFor > matches checkouts across slashes and letter case
#[test]
fn matches_checkouts_across_slashes_and_case() {
    let reports = conflicts_for(
        &[scan(
            vec![pair("V:/repo/.worktrees/squad-a", B, vec![hunk()])],
            vec![],
        )],
        &[checkout(1, "V:\\repo\\.worktrees\\Squad-A"), checkout(2, B)],
    );
    assert_eq!(reports.get(&1).map(|r| r.sequences.clone()), Some(vec![2]));
}

// conflictModel.test.ts > conflictsFor > marks an item whose checkout overlaps the main checkout
#[test]
fn marks_an_item_overlapping_the_main_checkout() {
    let reports = conflicts_for(
        &[scan(vec![], vec![main_lane("/repo", vec![hunk()])])],
        &[checkout(3, "/repo")],
    );
    assert_eq!(reports.get(&3), Some(&report(&[], true)));
}

// conflictModel.test.ts > conflictsFor > ignores a main lane that reports no conflicting hunks
#[test]
fn ignores_a_main_lane_without_conflicting_hunks() {
    assert_eq!(
        conflicts_for(
            &[scan(vec![], vec![main_lane("/repo", vec![])])],
            &[checkout(3, "/repo")]
        )
        .len(),
        0
    );
}

// conflictModel.test.ts > conflictsFor > leaves an item that overlaps nothing out of the reports
#[test]
fn leaves_an_item_without_overlap_out() {
    assert!(!conflicts_for(&[scan(vec![], vec![])], &[checkout(4, A)]).contains_key(&4));
}

// conflictModel.test.ts > conflictsFor > ignores a pair whose checkouts no open item uses
#[test]
fn ignores_a_pair_no_open_item_uses() {
    assert_eq!(
        conflicts_for(
            &[scan(
                vec![pair("/other/x", "/other/y", vec![hunk()])],
                vec![]
            )],
            &[checkout(1, A)]
        )
        .len(),
        0
    );
}

// conflictModel.test.ts > conflictsFor > does not link an item to itself
#[test]
fn does_not_link_an_item_to_itself() {
    assert_eq!(
        conflicts_for(
            &[scan(vec![pair(A, A, vec![hunk()])], vec![])],
            &[checkout(1, A)]
        )
        .len(),
        0
    );
}

// conflictModel.test.ts > conflictsFor > lists the linked items in ascending order
#[test]
fn lists_linked_items_ascending() {
    let c = "/repo/.worktrees/squad-c";
    let d = "/repo/.worktrees/squad-d";
    let reports = conflicts_for(
        &[scan(
            vec![pair(A, d, vec![hunk()]), pair(A, c, vec![hunk()])],
            vec![],
        )],
        &[checkout(1, A), checkout(3, c), checkout(5, d)],
    );
    assert_eq!(
        reports.get(&1).map(|r| r.sequences.clone()),
        Some(vec![3, 5])
    );
}

// conflictModel.test.ts > describeConflicts > names the linked items, then the main checkout
#[test]
fn describe_names_linked_items_then_main() {
    assert_eq!(
        describe_conflicts(&report(&[3, 5], true)),
        ["#3", "#5", "checkout chính"]
    );
}

// conflictModel.test.ts > describeConflicts > names only the items when the main checkout is clear
#[test]
fn describe_names_only_items_when_main_is_clear() {
    assert_eq!(describe_conflicts(&report(&[3], false)), ["#3"]);
}

// conflictModel.test.ts > describeConflicts > names nothing for a report with no overlap
#[test]
fn describe_names_nothing_without_overlap() {
    assert_eq!(describe_conflicts(&report(&[], false)).len(), 0);
}
