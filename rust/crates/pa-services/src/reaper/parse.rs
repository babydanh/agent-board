//! What the reaper reads from omp, `DevTools` and the process listing
//! (the pure functions of `browserReaper.ts` and `browserReaperProbes.ts`).

use std::collections::{HashMap, HashSet};

use serde_json::Value;

/// The one daemon the reaper manages. Any other daemon name is left alone.
pub(super) const DAEMON_NAME: &str = "omp.browser.headless";
/// The only host the reaper probes.
pub(super) const LOOPBACK_HOST: &str = "127.0.0.1";
const DEVTOOLS_PREFIX: &str = "DevTools listening on ws://";
const BYTES_PER_MB: f64 = 1024.0 * 1024.0;
const BYTES_PER_KIB: f64 = 1024.0;

/// A ready, managed headless browser, as the listing describes it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Candidate {
    pub(super) id: String,
    pub(super) pid: i64,
    pub(super) project_dir: String,
    pub(super) started_at: f64,
    pub(super) ready_match: String,
}

/// The daemon as `omp ps info` describes it now.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DaemonInfo {
    pub(super) id: String,
    /// `None` once the daemon has exited.
    pub(super) pid: Option<f64>,
    pub(super) started_at: f64,
    pub(super) state: String,
    pub(super) ready_match: String,
}

/// One process of the memory listing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ProcessRow {
    pub(super) pid: f64,
    pub(super) ppid: f64,
    pub(super) working_set_bytes: f64,
}

/// JSON text without a leading byte-order mark, as Node strips it.
pub(super) fn parse_json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
        .map_err(|error| error.to_string())
}

/// `parseHeadlessBrowsers`: ready, `persist: false`, `detached: false`, inside a
/// project entry.
///
/// # Errors
/// Only when the listing is not an array.
pub(super) fn parse_headless_browsers(listing: &Value) -> Result<Vec<Candidate>, String> {
    let entries = listing
        .as_array()
        .ok_or_else(|| "omp ps did not print a JSON array".to_owned())?;
    let mut found = Vec::new();
    for entry in entries.iter().filter(|entry| entry.is_object()) {
        if entry["kind"] != "project" {
            continue;
        }
        let (Some(project_dir), Some(daemons)) =
            (entry["projectDir"].as_str(), entry["daemons"].as_array())
        else {
            continue;
        };
        if project_dir.is_empty() {
            continue;
        }
        found.extend(
            daemons
                .iter()
                .filter_map(|daemon| candidate(daemon, project_dir)),
        );
    }
    Ok(found)
}

fn candidate(daemon: &Value, project_dir: &str) -> Option<Candidate> {
    if !daemon.is_object() || daemon["name"] != DAEMON_NAME || daemon["state"] != "ready" {
        return None;
    }
    // Both flags must be present and false. Anything else belongs to someone else.
    if daemon["persist"] != false || daemon["detached"] != false {
        return None;
    }
    let pid = daemon["pid"]
        .as_f64()
        .filter(|pid| pid.fract() == 0.0 && *pid > 0.0)?;
    let started_at = daemon["startedAt"].as_f64().filter(|at| at.is_finite())?;
    Some(Candidate {
        id: daemon["id"].as_str()?.to_owned(),
        pid: whole(pid)?,
        project_dir: project_dir.to_owned(),
        started_at,
        ready_match: daemon["readyMatch"].as_str()?.to_owned(),
    })
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a whole number checked to fit i64 first"
)]
fn whole(value: f64) -> Option<i64> {
    (value.fract() == 0.0 && value.abs() < 9.0e15).then_some(value as i64)
}

/// `devToolsPort`: the loopback port a daemon's `readyMatch` names. Any host
/// but 127.0.0.1 is refused.
pub(super) fn devtools_port(ready_match: &str) -> Option<u16> {
    let rest = &ready_match[ready_match.find(DEVTOOLS_PREFIX)? + DEVTOOLS_PREFIX.len()..];
    // `ws://([^/\s]+):(\d+)/`: the host runs to the last colon before the first slash.
    let authority = &rest[..rest.find('/')?];
    if authority.chars().any(char::is_whitespace) {
        return None;
    }
    let (host, port) = authority.rsplit_once(':')?;
    if host != LOOPBACK_HOST || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    port.parse::<u16>().ok().filter(|port| *port >= 1)
}

/// `countPageTargets`: the page targets in a `DevTools` `/json/list` body.
///
/// # Errors
/// When the body is not a list.
pub(super) fn count_page_targets(body: &Value) -> Result<usize, String> {
    let targets = body
        .as_array()
        .ok_or_else(|| "DevTools /json/list did not return a list".to_owned())?;
    Ok(targets
        .iter()
        .filter(|target| target.is_object() && target["type"] == "page")
        .count())
}

/// `isStopTimedOut`: the deadline killed it, or omp said "timed out".
pub(super) fn is_stop_timed_out(stdout: &str, stderr: &str, timed_out: bool) -> bool {
    timed_out
        || format!("{stdout}\n{stderr}")
            .to_lowercase()
            .contains("timed out")
}

/// `parseDaemonInfo`.
///
/// # Errors
/// When the reply does not describe one daemon.
pub(super) fn parse_daemon_info(value: &Value) -> Result<DaemonInfo, String> {
    let field = |name: &str| value.get(name).unwrap_or(&Value::Null);
    match (
        field("id").as_str(),
        field("startedAt").as_f64(),
        field("state").as_str(),
        field("readyMatch").as_str(),
    ) {
        (Some(id), Some(started_at), Some(state), Some(ready_match)) => Ok(DaemonInfo {
            id: id.to_owned(),
            pid: field("pid").as_f64(),
            started_at,
            state: state.to_owned(),
            ready_match: ready_match.to_owned(),
        }),
        _ => Err("omp ps info did not describe a daemon".to_owned()),
    }
}

/// `ompDirArgument`: a drive-root project (`D:`) is passed as `D:\`, since a bare
/// `X:` means the child's current directory on that drive.
pub(super) fn omp_dir_argument(project_dir: &str) -> String {
    let bytes = project_dir.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        format!("{project_dir}\\")
    } else {
        project_dir.to_owned()
    }
}

/// `parseWindowsProcessRows`: one object or an array of them; anything else is none.
pub(super) fn parse_windows_process_rows(stdout: &str) -> Vec<ProcessRow> {
    let Ok(payload) = parse_json(stdout) else {
        return Vec::new();
    };
    let items = match payload {
        Value::Array(items) => items,
        other => vec![other],
    };
    items
        .iter()
        .filter_map(|item| {
            Some(ProcessRow {
                pid: item.get("ProcessId")?.as_f64()?,
                ppid: item.get("ParentProcessId")?.as_f64()?,
                working_set_bytes: item.get("WorkingSetSize")?.as_f64()?,
            })
        })
        .collect()
}

/// `parsePsProcessRows`: three whole-number columns, RSS in KiB.
pub(super) fn parse_ps_process_rows(stdout: &str) -> Vec<ProcessRow> {
    stdout
        .lines()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            let [id, parent, rss] = columns.as_slice() else {
                return None;
            };
            let number = |text: &str| {
                text.bytes()
                    .all(|b| b.is_ascii_digit())
                    .then(|| text.parse::<f64>().ok())
                    .flatten()
            };
            Some(ProcessRow {
                pid: number(id)?,
                ppid: number(parent)?,
                working_set_bytes: number(rss)? * BYTES_PER_KIB,
            })
        })
        .collect()
}

/// `treeWorkingSetBytes`: `root` and every process below it; 0 when it is not listed.
pub(super) fn tree_working_set_bytes(rows: &[ProcessRow], root: f64) -> f64 {
    let is_root = |row: &&ProcessRow| row.pid.to_bits() == root.to_bits();
    if !rows.iter().any(|row| is_root(&row)) {
        return 0.0;
    }
    let mut children: HashMap<u64, Vec<&ProcessRow>> = HashMap::new();
    for row in rows {
        children.entry(row.ppid.to_bits()).or_default().push(row);
    }
    let mut seen = HashSet::new();
    let mut stack: Vec<&ProcessRow> = rows.iter().filter(is_root).take(1).collect();
    let mut total = 0.0;
    while let Some(row) = stack.pop() {
        if !seen.insert(row.pid.to_bits()) {
            continue;
        }
        total += row.working_set_bytes;
        stack.extend(children.get(&row.pid.to_bits()).into_iter().flatten());
    }
    total
}

/// `roundMb`: one decimal.
pub(super) fn round_mb(bytes: f64) -> f64 {
    (bytes / BYTES_PER_MB * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn daemon() -> Value {
        json!({
            "name": DAEMON_NAME, "state": "ready", "persist": false, "detached": false,
            "id": "b1", "pid": 42, "startedAt": 1000,
            "readyMatch": "DevTools listening on ws://127.0.0.1:9222/devtools/browser/x",
        })
    }

    fn listing(daemon: &Value) -> Value {
        json!([{ "kind": "project", "projectDir": "/w", "daemons": [daemon] }])
    }

    #[test]
    fn listing_should_keep_a_ready_managed_browser() {
        let found = parse_headless_browsers(&listing(&daemon())).unwrap();
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn listing_should_leave_persist_daemons_alone() {
        let mut daemon = daemon();
        daemon["persist"] = json!(true);
        assert_eq!(parse_headless_browsers(&listing(&daemon)), Ok(Vec::new()));
    }

    #[test]
    fn listing_should_leave_a_daemon_without_flags_alone() {
        let mut daemon = daemon();
        daemon.as_object_mut().unwrap().remove("detached");
        assert_eq!(parse_headless_browsers(&listing(&daemon)), Ok(Vec::new()));
    }

    #[test]
    fn listing_should_refuse_a_non_array() {
        assert!(parse_headless_browsers(&json!({})).is_err());
    }

    #[test]
    fn devtools_port_should_read_a_loopback_endpoint() {
        assert_eq!(
            devtools_port("DevTools listening on ws://127.0.0.1:9222/devtools/browser/x"),
            Some(9222)
        );
    }

    #[test]
    fn devtools_port_should_refuse_another_host() {
        assert_eq!(
            devtools_port("DevTools listening on ws://localhost:9222/x"),
            None
        );
    }

    #[test]
    fn devtools_port_should_refuse_a_port_out_of_range() {
        assert_eq!(
            devtools_port("DevTools listening on ws://127.0.0.1:70000/x"),
            None
        );
    }

    #[test]
    fn page_targets_should_count_pages_only() {
        let body = json!([{ "type": "page" }, { "type": "service_worker" }, { "type": "page" }]);
        assert_eq!(count_page_targets(&body), Ok(2));
    }

    #[test]
    fn stop_should_count_omps_own_timeout_words() {
        assert!(is_stop_timed_out("", "Stop Timed Out after 5s", false));
    }

    #[test]
    fn dir_argument_should_end_a_drive_root_with_a_backslash() {
        assert_eq!(omp_dir_argument("D:"), "D:\\");
    }

    #[test]
    fn dir_argument_should_keep_a_folder() {
        assert_eq!(omp_dir_argument("D:\\work"), "D:\\work");
    }

    #[test]
    fn windows_rows_should_accept_one_object() {
        let rows = parse_windows_process_rows(
            r#"{"ProcessId":4,"ParentProcessId":1,"WorkingSetSize":2048}"#,
        );
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn ps_rows_should_turn_kib_into_bytes() {
        let rows = parse_ps_process_rows("  4   1  2\nbad line\n");
        assert_eq!(rows[0].working_set_bytes, 2048.0);
    }

    #[test]
    fn tree_should_sum_the_root_and_its_descendants() {
        let row = |pid: f64, ppid: f64, bytes: f64| ProcessRow {
            pid,
            ppid,
            working_set_bytes: bytes,
        };
        let rows = [
            row(10.0, 1.0, 1.0),
            row(11.0, 10.0, 2.0),
            row(12.0, 11.0, 4.0),
            row(13.0, 1.0, 8.0),
        ];
        assert_eq!(tree_working_set_bytes(&rows, 10.0), 7.0);
    }

    #[test]
    fn tree_should_be_zero_without_the_root() {
        assert_eq!(tree_working_set_bytes(&[], 10.0), 0.0);
    }

    #[test]
    fn round_mb_should_keep_one_decimal() {
        assert_eq!(round_mb(50.0 * 1024.0 * 1024.0), 50.0);
    }
}
