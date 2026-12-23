//! Where omp is, for the features that run it.

use pa_domain::company::native_launch::{RunnerCommand, resolve_omp_command};

use super::Config;
use crate::company::omp::OsLaunchHost;

/// The configured command, else the installed one; `None` when there is none.
pub(super) fn command(config: &Config) -> Option<RunnerCommand> {
    let found = || resolve_omp_command(&OsLaunchHost, &config.static_dir).ok();
    config.omp.clone().or_else(found)
}
