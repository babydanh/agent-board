//! Port of `server/src/company/workItems/conflictModel.ts` (tests:
//! `server/__tests__/conflictModel.test.ts`, ported in `conflict_tests.rs`): which open items the
//! ledger reports as overlapping. A lane in a scan is a checkout path, so an item matches a lane by
//! its checkout key. A pair with conflicts links both items; a main entry with conflicts marks its
//! item as overlapping the main checkout. Pure.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use pa_protocol::messages::LedgerOverlapScan;

use super::scheduler::checkout_key;

/// One open item and the checkout it works in: its worktree, or the repo when it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictCheckout {
    /// The item's #n.
    pub sequence: i64,
    /// Its checkout path.
    pub checkout: String,
}

/// What one item overlaps right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictReport {
    /// The #n of each other open item this one overlaps, ascending.
    pub sequences: Vec<i64>,
    /// Whether it overlaps the main checkout's dirty files.
    pub main: bool,
}

/// The overlaps of each checkout, keyed by item #n. An item with no overlap is absent.
#[must_use]
pub fn conflicts_for(
    scans: &[LedgerOverlapScan],
    checkouts: &[ConflictCheckout],
) -> BTreeMap<i64, ConflictReport> {
    let sequence_by_key: HashMap<String, i64> = checkouts
        .iter()
        .map(|entry| (checkout_key(&entry.checkout), entry.sequence))
        .collect();
    let mut links: HashMap<i64, BTreeSet<i64>> = HashMap::new();
    let mut main_hits: HashSet<i64> = HashSet::new();
    for scan in scans {
        for pair in scan.pairs.iter().filter(|pair| !pair.conflicts.is_empty()) {
            let a = sequence_by_key.get(&checkout_key(&pair.a));
            let b = sequence_by_key.get(&checkout_key(&pair.b));
            let (Some(&a), Some(&b)) = (a, b) else {
                continue;
            };
            if a == b {
                continue;
            }
            links.entry(a).or_default().insert(b);
            links.entry(b).or_default().insert(a);
        }
        for lane in scan.main.iter().filter(|lane| !lane.conflicts.is_empty()) {
            if let Some(&sequence) = sequence_by_key.get(&checkout_key(&lane.lane)) {
                main_hits.insert(sequence);
            }
        }
    }
    let mut reports = BTreeMap::new();
    for entry in checkouts {
        let sequences: Vec<i64> = links
            .get(&entry.sequence)
            .map_or_default(|set| set.iter().copied().collect());
        let main = main_hits.contains(&entry.sequence);
        if sequences.is_empty() && !main {
            continue;
        }
        reports.insert(entry.sequence, ConflictReport { sequences, main });
    }
    reports
}

/// The names the board and the leader read for one report: "#3", "#5", then "checkout chính".
/// Empty when the report names no overlap.
#[must_use]
pub fn describe_conflicts(report: &ConflictReport) -> Vec<String> {
    let mut names: Vec<String> = report
        .sequences
        .iter()
        .map(|sequence| format!("#{sequence}"))
        .collect();
    if report.main {
        names.push("checkout chính".to_owned());
    }
    names
}
