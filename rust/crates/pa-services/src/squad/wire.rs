//! The squad state as the wire carries it (task 3.8). Node drops the pipe every slice shares on a
//! frame past 16M characters, and Node itself has no bound on a squad, so a folder whose squad grew
//! large must still open and stay live on the board. A state past [`STATE_MAX_BYTES`] once
//! serialized goes out shortened, never refused, in this order until it fits:
//! 1. finished runs (`done`, `dismissed`, `failed`, `stopped`) lose their history;
//! 2. finished runs go, the least recently updated first;
//! 3. the remaining runs lose their history and have their request clipped;
//! 4. no runs at all.
//!
//! A shortened state carries `truncated: true` beside `version` and `message`. Only the wire is
//! shortened: `squad-runs.json` and the service's state stay whole. Scope: a pure function, called
//! per frame; it keeps nothing.

use std::collections::HashSet;

use serde_json::{Value, json};

/// The largest state frame this slice sends, in bytes (Node's bound is 16M characters per frame).
pub(crate) const STATE_MAX_BYTES: usize = 8 * 1024 * 1024;

/// Characters of a run's request kept once the remaining runs are cut down (step 3).
const REQUEST_MINIMAL_CHARS: usize = 2_000;

/// A run's statuses that end it.
const FINISHED: [&str; 4] = ["done", "dismissed", "failed", "stopped"];

fn size(value: &Value) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}

fn is_finished(run: &Value) -> bool {
    run["status"]
        .as_str()
        .is_some_and(|status| FINISHED.contains(&status))
}

fn runs_mut(state: &mut Value) -> Option<&mut Vec<Value>> {
    state.get_mut("message")?.get_mut("runs")?.as_array_mut()
}

/// `state` (`{version, message, …}`) as it fits in one frame; see the module doc.
pub(crate) fn wire_state(mut state: Value) -> Value {
    if size(&state) <= STATE_MAX_BYTES {
        return state;
    }
    state["truncated"] = json!(true);
    for step in 0..4 {
        let excess = size(&state).saturating_sub(STATE_MAX_BYTES);
        let Some(runs) = runs_mut(&mut state).filter(|_| excess > 0) else {
            break;
        };
        match step {
            0 => clear_finished_history(runs),
            1 => drop_finished(runs, excess),
            2 => cut_down(runs),
            _ => runs.clear(),
        }
    }
    state
}

fn clear_finished_history(runs: &mut [Value]) {
    for run in runs.iter_mut().filter(|run| is_finished(run)) {
        run["history"] = json!([]);
    }
}

/// Drops finished runs, least recently updated first, until `excess` bytes are gone.
fn drop_finished(runs: &mut Vec<Value>, excess: usize) {
    let mut finished: Vec<(String, usize)> = runs
        .iter()
        .enumerate()
        .filter(|(_, run)| is_finished(run))
        .map(|(at, run)| (run["updatedAt"].as_str().unwrap_or_default().to_owned(), at))
        .collect();
    finished.sort();
    let mut left = excess;
    let mut gone = HashSet::new();
    for (_, at) in finished {
        if left == 0 {
            break;
        }
        // The run's bytes and its comma.
        left = left.saturating_sub(size(&runs[at]) + 1);
        gone.insert(at);
    }
    let mut at = 0;
    runs.retain(|_| {
        at += 1;
        !gone.contains(&(at - 1))
    });
}

fn cut_down(runs: &mut [Value]) {
    for run in runs.iter_mut() {
        run["history"] = json!([]);
        if let Some(request) = run["request"].as_str() {
            let clipped: String = request.chars().take(REQUEST_MINIMAL_CHARS).collect();
            run["request"] = json!(clipped);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{STATE_MAX_BYTES, wire_state};

    fn at(second: u32) -> String {
        format!("2026-05-01T08:{:02}:{:02}.000Z", second / 60, second % 60)
    }

    /// A run with `events` history events of 2,000 three-byte characters each.
    fn run(id: &str, status: &str, second: u32, events: usize, request: &str) -> Value {
        let event = json!({ "at": at(second), "kind": "turn", "message": "ữ".repeat(2000) });
        json!({
            "id": id, "request": request, "status": status, "turns": 1, "maxTurns": 10,
            "progress": { "done": 0, "total": 0 }, "history": vec![event; events],
            "createdAt": at(second), "updatedAt": at(second),
        })
    }

    fn state(runs: &[Value]) -> Value {
        json!({ "version": 3, "message": {
            "type": "companySquad", "workspacePath": "/w", "revision": 1, "runs": runs,
        } })
    }

    fn size(value: &Value) -> usize {
        serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
    }

    fn runs(state: &Value) -> &Vec<Value> {
        state["message"]["runs"]
            .as_array()
            .unwrap_or_else(|| panic!("runs"))
    }

    fn ids(state: &Value) -> Vec<&str> {
        runs(state)
            .iter()
            .filter_map(|run| run["id"].as_str())
            .collect()
    }

    #[test]
    fn a_state_within_the_bound_should_go_out_as_it_is() {
        let state = state(&[run("a", "done", 1, 3, "Việc")]);
        assert_eq!(wire_state(state.clone()), state);
    }

    #[test]
    fn finished_runs_should_lose_their_history_first_and_a_running_one_keep_it() {
        let mut all: Vec<Value> = (0..30)
            .map(|n| run(&format!("d{n}"), "done", n, 60, "Việc"))
            .collect();
        all.push(run("w", "working", 99, 60, "Việc"));
        let shortened = wire_state(state(&all));
        assert!(size(&shortened) <= STATE_MAX_BYTES, "{}", size(&shortened));
        assert_eq!(shortened["truncated"], json!(true));
        assert_eq!(runs(&shortened).len(), 31, "every run still listed");
        let working = &runs(&shortened)[30];
        assert_eq!(working["history"].as_array().map(Vec::len), Some(60));
        assert_eq!(runs(&shortened)[0]["history"], json!([]));
    }

    #[test]
    fn the_oldest_finished_runs_should_go_when_their_history_is_not_enough() {
        let big = "x".repeat(400_000);
        let mut all: Vec<Value> = (0..30)
            .map(|n| run(&format!("d{n}"), "failed", n, 0, &big))
            .collect();
        all.insert(5, run("w", "proposed", 0, 2, &big));
        let shortened = wire_state(state(&all));
        assert!(size(&shortened) <= STATE_MAX_BYTES, "{}", size(&shortened));
        assert_eq!(shortened["truncated"], json!(true));
        let kept = ids(&shortened);
        assert!(kept.contains(&"w") && kept.contains(&"d29"), "{kept:?}");
        assert!(
            !kept.contains(&"d0"),
            "the oldest finished run goes first: {kept:?}"
        );
        let mut order: Vec<String> = (0..30).map(|n| format!("d{n}")).collect();
        order.insert(5, "w".to_owned());
        let positions: Vec<Option<usize>> = kept
            .iter()
            .map(|id| order.iter().position(|known| known == id))
            .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "the order stays: {kept:?}"
        );
        let working = runs(&shortened).iter().find(|run| run["id"] == "w");
        assert_eq!(
            working
                .and_then(|run| run["history"].as_array())
                .map(Vec::len),
            Some(2)
        );
    }

    #[test]
    fn running_runs_past_the_bound_alone_should_go_out_minimal_and_flagged() {
        let big = "x".repeat(4 * 1024 * 1024);
        let all = vec![
            run("a", "working", 1, 60, &big),
            run("b", "planning", 2, 60, &big),
            run("c", "proposed", 3, 60, &big),
        ];
        let shortened = wire_state(state(&all));
        assert!(size(&shortened) <= STATE_MAX_BYTES, "{}", size(&shortened));
        assert_eq!(shortened["truncated"], json!(true));
        assert_eq!(ids(&shortened), vec!["a", "b", "c"]);
        assert_eq!(shortened["message"]["type"], "companySquad");
        assert_eq!(shortened["version"], 3);
    }
}
