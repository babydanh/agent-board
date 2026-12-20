//! The state machine of one run, whichever CLI it drives: Claude Code or agy.

use pa_domain::company::agy;
use pa_domain::company::claude;
use serde_json::Value;

/// Which command line a run drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Claude,
    Agy,
}

impl Kind {
    /// The notification that carries this kind's run views.
    pub(super) fn view_method(self) -> &'static str {
        match self {
            Self::Claude => "runners.claudeView",
            Self::Agy => "runners.agyView",
        }
    }
}

/// One run's state: the Claude Code or the agy machine of `pa-domain`.
#[derive(Debug)]
pub(super) enum Machine {
    Claude(claude::run::Run),
    Agy(agy::run::Run),
}

impl Machine {
    pub(super) fn is_running(&self) -> bool {
        match self {
            Self::Claude(run) => run.is_running(),
            Self::Agy(run) => run.is_running(),
        }
    }

    pub(super) fn view(&self, run_id: &str) -> Value {
        match self {
            Self::Claude(run) => run.view(run_id),
            Self::Agy(run) => run.view(run_id),
        }
    }

    pub(super) fn set_pid(&mut self, pid: Option<u32>) {
        match self {
            Self::Claude(run) => run.set_pid(pid),
            Self::Agy(run) => run.set_pid(pid),
        }
    }

    /// One stream line; true when listeners should hear of a change.
    pub(super) fn on_line(&mut self, line: &str) -> bool {
        match self {
            Self::Claude(run) => run.on_line(line),
            Self::Agy(run) => run.on_line(line),
        }
    }

    /// The process closed; true when this ended the run.
    pub(super) fn on_close(&mut self, code: Option<i32>, stderr: &str, result_max: usize) -> bool {
        match self {
            Self::Claude(run) => run.on_close(code, stderr, result_max),
            Self::Agy(run) => run.on_close(code, result_max),
        }
    }

    pub(super) fn on_spawn_error(&mut self, not_found: bool, detail: &str) -> bool {
        match self {
            Self::Claude(run) => run.on_spawn_error(not_found, detail),
            Self::Agy(run) => run.on_spawn_error(not_found, detail),
        }
    }

    pub(super) fn on_timeout(&mut self) -> bool {
        match self {
            Self::Claude(run) => run.on_timeout(),
            Self::Agy(run) => run.on_timeout(),
        }
    }

    pub(super) fn on_kill(&mut self) -> bool {
        match self {
            Self::Claude(run) => run.on_kill(),
            Self::Agy(run) => run.on_kill(),
        }
    }
}
