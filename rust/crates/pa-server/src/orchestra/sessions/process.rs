//! Which processes run. In doubt one counts as running: its session is then only read.

use std::collections::HashSet;

use pa_os::supervisor::{NativeOs, ProcessOs as _};

/// The test of this machine, read once for a whole list.
pub(super) fn alive() -> impl Fn(u32) -> bool {
    let links = NativeOs.parent_links().ok();
    let pids: Option<HashSet<u32>> = links.map(|links| links.iter().map(|l| l.pid).collect());
    move |pid| pids.as_ref().is_none_or(|pids| pids.contains(&pid))
}
