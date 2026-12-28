//! Which processes run. In doubt one counts as running: its session is then only read.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use pa_os::supervisor::{NativeOs, ProbeResult, ProcessOs as _};

/// Start times are read a little coarsely.
const START_SLACK_MS: u128 = 2_000;

/// The test of this machine, its table read once for a whole list: whether the process of a number
/// runs and can be the one that wrote at that time. After a restart of the computer the number may
/// be another program's.
pub(super) fn alive() -> impl Fn(u32, SystemTime) -> bool {
    let links = NativeOs.parent_links().ok();
    let pids: Option<HashSet<u32>> = links.map(|links| links.iter().map(|l| l.pid).collect());
    move |pid, written| {
        pids.as_ref().is_none_or(|pids| pids.contains(&pid)) && wrote(NativeOs.probe(pid), written)
    }
}

/// A process that began after the record was last written did not write it.
fn wrote(probe: ProbeResult, written: SystemTime) -> bool {
    match probe {
        ProbeResult::Absent => false,
        ProbeResult::Unknown(_) => true,
        ProbeResult::Running(found) => {
            let written = written.duration_since(UNIX_EPOCH).unwrap_or_default();
            let latest = written.as_millis() + START_SLACK_MS;
            found
                .start_time_ms
                .is_none_or(|start| u128::from(start) <= latest)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_began_after_the_record_did_not_write_it() {
        let alive = alive();
        let me = std::process::id();
        assert!(alive(me, SystemTime::now()));
        assert!(!alive(me, UNIX_EPOCH));
    }
}
