//! Ledger constants (`server/src/ledger/constants.ts`): every number, path segment
//! and user-visible string the Rust ledger uses, with the Node values.

use std::time::Duration;

/// The activity-ledger `SQLite` file under the home folder; omp writes it, the ledger only reads it.
pub(crate) const DB_SEGMENTS: [&str; 3] = [".omp", "agent", "activity.db"];
/// `who.py`; the ledger runs exactly one subcommand from it: `send`.
pub(crate) const WHO_SCRIPT_SEGMENTS: [&str; 3] = [".omp", "scripts", "who.py"];
/// `overlap.py`; always run without `--notify`, which would write into activity.db.
pub(crate) const OVERLAP_SCRIPT_SEGMENTS: [&str; 3] = [".omp", "scripts", "overlap.py"];
pub(crate) const TOOL_USAGE_SCRIPT_SEGMENTS: [&str; 3] = [".omp", "scripts", "tool-usage.py"];
pub(crate) const TOOL_USAGE_FILE_SEGMENTS: [&str; 3] = [".omp", "agent", "tool-usage.json"];
pub(crate) const TOOL_USAGE_TIMEOUT: Duration = Duration::from_secs(180);
pub(crate) const TOOL_USAGE_MAX_BYTES: usize = 16_384;
pub(crate) const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// Agent kind of a session row that names none.
pub(crate) const DEFAULT_AGENT_KIND: &str = "main";

pub(crate) const POLL_INTERVAL_MS: i64 = 10_000;
/// A request keeps the poll alive for this long after it arrives.
pub(crate) const ACTIVITY_WINDOW_MS: i64 = 2 * 60_000;
pub(crate) const DAY_MS: i64 = 24 * 60 * 60_000;
/// A session is live when its heartbeat is at most this old and it has not ended.
pub(crate) const SESSION_LIVE_MS: i64 = 60_000;
pub(crate) const CALLS_SHORT_MS: i64 = 5 * 60_000;
pub(crate) const CALLS_LONG_MS: i64 = 30 * 60_000;

/// A repo an agent touched within `GIT_BUSY_WINDOW_MS` is re-read this often.
pub(crate) const GIT_REFRESH_MS: i64 = 2 * 60_000;
/// A quiet repo is re-read this often: each read is about six git calls per checkout.
pub(crate) const GIT_IDLE_REFRESH_MS: i64 = 15 * 60_000;
pub(crate) const GIT_BUSY_WINDOW_MS: i64 = 10 * 60_000;
pub(crate) const GIT_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const GIT_MAX_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const REPO_CAP: usize = 24;
pub(crate) const SHORT_SHA_LENGTH: usize = 8;
pub(crate) const SHORT_ID_LENGTH: usize = 8;

pub(crate) const OVERLAP_INTERVAL_MS: i64 = 15 * 60_000;
pub(crate) const OVERLAP_BASE: &str = "origin/main";
pub(crate) const OVERLAP_BUDGET_SECONDS: u64 = 60;
/// Budget plus slack: the script stops itself at the budget; this only bounds a hang.
pub(crate) const OVERLAP_TIMEOUT: Duration = Duration::from_secs(OVERLAP_BUDGET_SECONDS + 30);
pub(crate) const OVERLAP_MAX_BYTES: usize = 8 * 1024 * 1024;

/// The spam rule (documented in CLAUDE.md): window, calls per window, same intent per window, lookback.
pub(crate) const SPAM_WINDOW_MINUTES: i64 = 5;
pub(crate) const SPAM_CALLS_PER_WINDOW: i64 = 60;
pub(crate) const SPAM_SAME_INTENT_PER_WINDOW: i64 = 12;
pub(crate) const SPAM_LOOKBACK_MINUTES: i64 = 30;

pub(crate) const TIMELINE_BUCKETS: i64 = 60;
pub(crate) const TIMELINE_MAX_LANES: usize = 150;
pub(crate) const TIMELINE_MAX_SHARED: usize = 200;
/// Per-bucket cap on distinct intents and files.
pub(crate) const TIMELINE_LIST_MAX: usize = 20;

/// Ended sessions the view shows, the newest first; the ledger itself never forgets one.
pub(crate) const ENDED_SESSIONS_MAX: usize = 200;
pub(crate) const PENDING_MAX: usize = 200;
pub(crate) const NOTICES_MAX: usize = 50;
pub(crate) const NOTICE_CONTENT_MAX: usize = 400;
pub(crate) const MAIN_WRITES_MAX: usize = 50;
pub(crate) const FILE_HISTORY_MAX: usize = 200;
pub(crate) const AGENT_MESSAGES_MAX: usize = 200;

pub(crate) const SEND_TEXT_MAX: usize = 4000;
pub(crate) const SEND_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const SEND_OUTPUT_MAX_BYTES: usize = 16 * 1024;
pub(crate) const SEND_REASON_MAX: usize = 300;
pub(crate) const PATH_MAX: usize = 1024;
pub(crate) const DIFF_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const DIFF_MAX_BYTES: usize = 200_000;
pub(crate) const DEV_NULL: &str = "/dev/null";

pub(crate) const REASON_BAD_SESSION: &str = "Mã session không hợp lệ.";
pub(crate) const REASON_EMPTY_TEXT: &str = "Tin nhắn đang trống.";
pub(crate) const REASON_TEXT_TOO_LONG: &str = "Tin nhắn quá dài (tối đa 4000 ký tự).";
pub(crate) const REASON_TEXT_NUL: &str = "Tin nhắn chứa ký tự không hợp lệ.";
pub(crate) const REASON_SEND_TIMEOUT: &str = "Gửi quá lâu; chưa rõ đã gửi hay chưa.";
pub(crate) const REASON_SEND_FAILED: &str = "Không gửi được tin nhắn.";
pub(crate) const REASON_WORKTREE_UNKNOWN: &str =
    "Worktree không nằm trong danh sách đang theo dõi.";
pub(crate) const REASON_PATH_INVALID: &str = "Đường dẫn không hợp lệ.";
pub(crate) const REASON_DIFF_EMPTY: &str = "Không có thay đổi so với HEAD.";
pub(crate) const REASON_DIFF_TIMEOUT: &str = "Lấy diff quá lâu; thử lại sau.";
pub(crate) const REASON_DIFF_FAILED: &str = "Không lấy được diff của file này.";
pub(crate) const GIT_ERROR_PREFIX: &str = "Git không đọc được:";
pub(crate) const GIT_PROBLEM_STATUS: &str = "trạng thái";
pub(crate) const GIT_PROBLEM_BASE: &str = "so với origin/main";
pub(crate) const GIT_PROBLEM_LAST_COMMIT: &str = "commit cuối";
pub(crate) const GIT_PROBLEM_UPSTREAM: &str = "commit chưa đẩy";
pub(crate) const REASON_OVERLAP_TIMEOUT: &str = "Quét quá lâu; chưa rõ kết quả.";
pub(crate) const REASON_OVERLAP_TOO_LARGE: &str = "Kết quả quét quá lớn.";
pub(crate) const REASON_OVERLAP_UNREADABLE: &str = "Không đọc được kết quả quét.";
pub(crate) const REASON_OVERLAP_FORMAT: &str = "Kết quả quét không đúng định dạng.";
pub(crate) const REASON_OVERLAP_FAILED: &str = "Không chạy được overlap.py.";
pub(crate) const REASON_DB_MISSING: &str = "Không tìm thấy cơ sở dữ liệu hoạt động.";
pub(crate) const REASON_DB_UNREADABLE: &str = "Không đọc được cơ sở dữ liệu hoạt động.";
pub(crate) const REASON_TOOL_USAGE_TIMEOUT: &str = "Lệnh tạo thống kê quá thời gian.";
pub(crate) const REASON_TOOL_USAGE_FAILED: &str = "Không chạy được lệnh tạo thống kê.";
