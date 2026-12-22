//! Overlap scans (`overlap.ts`): reading one overlap.py run, and the record
//! each repo keeps between runs. The queue that runs one scan at a time lives
//! in the service.

use pa_protocol::messages::{
    LedgerOverlapConflict, LedgerOverlapHunk, LedgerOverlapMain, LedgerOverlapPair,
    LedgerOverlapScan, LedgerOverlapScanState,
};
use serde_json::Value;

use super::constants::{
    REASON_OVERLAP_FAILED, REASON_OVERLAP_FORMAT, REASON_OVERLAP_TIMEOUT, REASON_OVERLAP_TOO_LARGE,
    REASON_OVERLAP_UNREADABLE,
};
use super::process::RunResult;
use super::text::{format_time, js_trim};

/// What one overlap.py run found.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OverlapFound {
    pub(crate) complete: bool,
    pub(crate) base: Option<String>,
    pub(crate) lanes: i64,
    pub(crate) pairs: Vec<LedgerOverlapPair>,
    pub(crate) main: Vec<LedgerOverlapMain>,
    pub(crate) pending: Vec<String>,
}

fn text_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn texts_of(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map_or_default(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect()
    })
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "line numbers and lane counts are whole numbers"
)]
fn number_of(value: Option<&Value>) -> i64 {
    value
        .and_then(Value::as_f64)
        .map_or(0, |number| number as i64)
}

fn conflicts_of(value: Option<&Value>) -> Vec<LedgerOverlapConflict> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .map(|conflict| LedgerOverlapConflict {
            file: text_of(conflict.get("file")),
            hunks: conflict
                .get("hunks")
                .and_then(Value::as_array)
                .map_or_default(|hunks| {
                    hunks
                        .iter()
                        .map(|hunk| LedgerOverlapHunk {
                            line: number_of(hunk.get("line")),
                            symbol: text_of(hunk.get("symbol")),
                            ours: texts_of(hunk.get("ours")),
                            theirs: texts_of(hunk.get("theirs")),
                        })
                        .collect()
                }),
        })
        .collect()
}

/// Reads one overlap.py run. Exit 2 means the budget ran out; the JSON flag covers the rest.
pub(crate) fn parse_result(result: &RunResult) -> Result<OverlapFound, String> {
    if result.timed_out {
        return Err(REASON_OVERLAP_TIMEOUT.to_owned());
    }
    if !result.ok {
        let stderr = js_trim(&result.stderr);
        return Err(if stderr.is_empty() {
            REASON_OVERLAP_FAILED
        } else {
            stderr
        }
        .to_owned());
    }
    if result.truncated {
        return Err(REASON_OVERLAP_TOO_LARGE.to_owned());
    }
    let Ok(raw) = serde_json::from_str::<Value>(&result.stdout) else {
        return Err(REASON_OVERLAP_UNREADABLE.to_owned());
    };
    let (Some(pairs), Some(main), Some(_)) = (
        raw.get("pairs").and_then(Value::as_array),
        raw.get("main").and_then(Value::as_array),
        raw.get("pending").and_then(Value::as_array),
    ) else {
        return Err(REASON_OVERLAP_FORMAT.to_owned());
    };
    Ok(OverlapFound {
        complete: result.code != Some(2) && raw.get("complete") != Some(&Value::Bool(false)),
        base: raw.get("base").and_then(Value::as_str).map(str::to_owned),
        lanes: number_of(raw.get("lanes")),
        pairs: pairs
            .iter()
            .map(|pair| LedgerOverlapPair {
                a: text_of(pair.get("a")),
                b: text_of(pair.get("b")),
                a_label: text_of(pair.get("a_label")),
                b_label: text_of(pair.get("b_label")),
                conflicts: conflicts_of(pair.get("conflicts")),
                auto: texts_of(pair.get("auto")),
            })
            .collect(),
        main: main
            .iter()
            .map(|lane| LedgerOverlapMain {
                lane: text_of(lane.get("lane")),
                label: text_of(lane.get("label")),
                conflicts: conflicts_of(lane.get("conflicts")),
            })
            .collect(),
        pending: texts_of(raw.get("pending")),
    })
}

/// One repo's scan record: its last result and when it finished.
#[derive(Debug, Clone)]
pub(crate) struct OverlapRecord {
    pub(crate) scan: LedgerOverlapScan,
    pub(crate) finished_ms: Option<i64>,
}

impl OverlapRecord {
    pub(crate) fn new(repo: String) -> Self {
        Self {
            scan: LedgerOverlapScan {
                repo,
                state: LedgerOverlapScanState::Idle,
                started_at: None,
                finished_at: None,
                base: None,
                lanes: 0,
                pairs: Vec::new(),
                main: Vec::new(),
                pending: Vec::new(),
                complete: false,
                error: None,
            },
            finished_ms: None,
        }
    }

    pub(crate) fn start(&mut self, now_ms: i64) {
        self.scan.state = LedgerOverlapScanState::Running;
        self.scan.started_at = Some(format_time(now_ms));
    }

    pub(crate) fn apply(&mut self, outcome: Result<OverlapFound, String>, now_ms: i64) {
        self.scan.finished_at = Some(format_time(now_ms));
        self.finished_ms = Some(now_ms);
        let scan = &mut self.scan;
        match outcome {
            Err(error) => {
                scan.state = LedgerOverlapScanState::Error;
                scan.error = Some(error);
                scan.complete = false;
                scan.base = None;
                scan.lanes = 0;
                scan.pairs = Vec::new();
                scan.main = Vec::new();
                scan.pending = Vec::new();
            }
            Ok(found) => {
                scan.state = if found.complete {
                    LedgerOverlapScanState::Done
                } else {
                    LedgerOverlapScanState::Partial
                };
                scan.error = None;
                scan.complete = found.complete;
                scan.base = found.base;
                scan.lanes = found.lanes;
                scan.pairs = found.pairs;
                scan.main = found.main;
                scan.pending = found.pending;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(stdout: &str, code: i64) -> RunResult {
        RunResult {
            ok: true,
            code: Some(code),
            stdout: stdout.to_owned(),
            stderr: String::new(),
            timed_out: false,
            truncated: false,
        }
    }

    #[test]
    fn a_finished_scan_should_be_complete() {
        let found = parse_result(&result(
            r#"{"base":"origin/main","lanes":[],"pairs":[],"main":[],"pending":[]}"#,
            0,
        ));
        assert_eq!(
            found.map(|f| (f.complete, f.base, f.lanes)),
            Ok((true, Some("origin/main".to_owned()), 0))
        );
    }

    #[test]
    fn exit_two_should_be_partial() {
        let found = parse_result(&result(r#"{"pairs":[],"main":[],"pending":[]}"#, 2));
        assert_eq!(found.map(|f| f.complete), Ok(false));
    }

    #[test]
    fn a_missing_list_should_be_a_format_error() {
        assert_eq!(
            parse_result(&result("{}", 0)),
            Err(REASON_OVERLAP_FORMAT.to_owned())
        );
    }

    #[test]
    fn a_failed_run_should_report_its_stderr() {
        let failed = RunResult {
            ok: false,
            stderr: " boom \n".to_owned(),
            ..result("", 1)
        };
        assert_eq!(parse_result(&failed), Err("boom".to_owned()));
    }
}
