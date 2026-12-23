//! Which processes run. In doubt one counts as running: its session is then only read.

/// The test of this machine, read once for a whole list.
#[cfg(not(windows))]
pub(super) fn alive() -> impl Fn(u32) -> bool {
    let proc = std::path::Path::new("/proc");
    // Without /proc (macOS) nothing can be told apart.
    let known = proc.is_dir();
    move |pid| !known || proc.join(pid.to_string()).exists()
}

#[cfg(windows)]
pub(super) fn alive() -> impl Fn(u32) -> bool {
    use std::os::windows::process::CommandExt as _;

    /// No console window flashes up.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let listed = std::process::Command::new(pa_os::system::system_program("tasklist"))
        .args(["/NH", "/FO", "CSV"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|output| output.status.success());
    // "name","pid",…
    let pids: Option<std::collections::HashSet<u32>> = listed.map(|output| {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.split("\",\"").nth(1)?.parse().ok())
            .collect()
    });
    move |pid| pids.as_ref().is_none_or(|pids| pids.contains(&pid))
}
