//! `constants.ts`, `config.ts` and the name checks the fleet commands share.

use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use crate::library::jsre::re;

pub(crate) const COMMAND_ISSUER: &str = "board-command";
pub(crate) const COMMAND_VERBS: [&str; 4] = [
    "snapshot-push",
    "clean-worktree",
    "run-tests",
    "staging-sync",
];
pub(crate) const COMMAND_PATH_MAX: usize = 500;
pub(crate) const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const CACHE: Duration = Duration::from_secs(15);
pub(crate) const STALE_AFTER_MS: f64 = 600_000.0;

pub(crate) const REASON_UNAVAILABLE: &str = "Cloud chưa được cấu hình hoặc hiện không khả dụng.";
pub(crate) const REASON_COMMAND_FAILED: &str = "Không thể tải dữ liệu Cloud từ hub.";
pub(crate) const REASON_HUB_FALLBACK: &str = "Hub đang nghỉ, nên chỉ hiện phiên tmux của máy đang chạy (chưa có nhánh, repo); máy đang ngủ chưa hiện.";
pub(crate) const REASON_BAD_INPUT: &str = "Tên máy, tên phiên hoặc nội dung việc không hợp lệ.";
pub(crate) const REASON_NO_TERMINAL: &str =
    "Board không có terminal (chạy với --no-terminal hoặc thiếu node-pty).";
pub(crate) const REASON_NO_MACHINE: &str =
    "Không tìm thấy máy này trong các tài khoản InstaBox đã đăng nhập.";
pub(crate) const REASON_NOT_REPORTED: &str =
    "Máy này chưa báo repository đó cho hub (đợi 30 giây rồi thử lại).";

pub(crate) const TASK_ENGINES: [&str; 2] = ["claude", "omp"];
pub(crate) const PROMPT_MAX: usize = 20_000;
pub(crate) const TERMINAL_ID_BASE: u64 = 900_000_000;
pub(crate) const ACCOUNT_CACHE: Duration = Duration::from_secs(600);
pub(crate) const INSTABOX_TIMEOUT: Duration = Duration::from_secs(120);
/// Giving a task: past the 300 s the machine itself is allowed for `cloud-giao`.
pub(crate) const TASK_TIMEOUT: Duration = Duration::from_secs(330);
pub(crate) const LAVISH_REMOTE_PORT: u16 = 4800;
pub(crate) const FORWARD_READY: Duration = Duration::from_secs(120);
pub(crate) const FORWARD_IDLE: Duration = Duration::from_mins(30);
pub(crate) const DIFF_MAX_BYTES: usize = 300_000;
pub(crate) const DIFF_NEW_FILES: usize = 20;
pub(crate) const DIFF_NEW_FILE_BYTES: usize = 20_000;
pub(crate) const HISTORY_LINES: usize = 50_000;
pub(crate) const HISTORY_MAX_BYTES: usize = 1_500_000;
pub(crate) const PEEK_MARKER: &str = "@@BOARD-PEEK@@";
pub(crate) const PEEK_TAIL_LINES: usize = 25;
pub(crate) const ASK_MIN_IDLE_S: f64 = 20.0;
pub(crate) const ASK_CACHE: Duration = Duration::from_secs(45);
pub(crate) const ASK_PEEK_TIMEOUT_S: u64 = 20;
pub(crate) const PROMPT_COUNT: usize = 5;
pub(crate) const PROMPT_MAX_CHARS: usize = 300;
pub(crate) const PROMPT_CACHE: Duration = Duration::from_secs(60);
pub(crate) const PROMPT_PEEK_TIMEOUT_S: u64 = 25;
pub(crate) const HUB_TASK_LIMIT: usize = 30;
pub(crate) const PROTECTED_BRANCHES: [&str; 5] =
    ["main", "master", "prod", "production", "staging"];
pub(crate) const CLEANUP_READBACK_TRIES: u32 = 12;
pub(crate) const CLEANUP_READBACK_GAP: Duration = Duration::from_secs(10);
pub(crate) const CLEANUP_SETTLE_POLL: Duration = Duration::from_secs(3);
pub(crate) const CLEANUP_SETTLE_TIMEOUT: Duration = Duration::from_mins(20);
pub(crate) const CLEANUP_MAX_STAGING: usize = 50;
pub(crate) const CLEANUP_MAX_JUNK: usize = 100;

static COMMAND_BRANCH: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9._/-]{1,100}$"));
static MACHINE_NAME: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-z0-9][a-z0-9-]{0,39}$"));
static SESSION_NAME: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"));
static TASK_REPO: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$"));
static LAVISH_KEY: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-f0-9]{8,64}$"));
static REPO_PATH_TAIL: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9._/-]{1,250}$"));

/// `FLEET_COMMAND_BRANCH`.
pub(crate) fn is_command_branch(value: &str) -> bool {
    COMMAND_BRANCH.is_match(value)
}

/// `FLEET_MACHINE_NAME`.
pub(crate) fn is_machine(value: &str) -> bool {
    MACHINE_NAME.is_match(value)
}

/// `FLEET_SESSION_NAME`.
pub(crate) fn is_session(value: &str) -> bool {
    SESSION_NAME.is_match(value)
}

/// `FLEET_TASK_SLUG` (the same pattern as a machine name).
pub(crate) fn is_task_slug(value: &str) -> bool {
    MACHINE_NAME.is_match(value)
}

/// A model's name: the same shape, so it is never read as a flag.
pub(crate) fn is_task_model(value: &str) -> bool {
    TASK_REPO.is_match(value)
}

/// `FLEET_TASK_REPO`.
pub(crate) fn is_task_repo(value: &str) -> bool {
    TASK_REPO.is_match(value)
}

/// `FLEET_LAVISH_KEY`.
pub(crate) fn is_lavish_key(value: &str) -> bool {
    LAVISH_KEY.is_match(value)
}

/// `FLEET_REPO_PATH`: `^/data/home/(?!.*\.\.)[A-Za-z0-9._/-]{1,250}$` (the regex crate has no
/// lookahead, so the `..` refusal is checked on its own).
pub(crate) fn is_repo_path(value: &str) -> bool {
    value
        .strip_prefix("/data/home/")
        .is_some_and(|tail| !tail.contains("..") && REPO_PATH_TAIL.is_match(tail))
}
