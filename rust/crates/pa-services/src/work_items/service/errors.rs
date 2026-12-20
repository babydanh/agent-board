//! Refusals and the Vietnamese texts the board shows (Node's `CompanyError` and `MESSAGE`).

use pa_domain::company::work_items::graph::DependsOnRefusal;
use pa_domain::company::work_items::js::clip;
use pa_domain::company::work_items::model::TextRefusal;
use pa_rpc::RpcError;

use super::PortError;

/// What a command refuses with: Node's `CompanyError` (a code) or a plain `Error` (no code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refusal {
    pub code: Option<String>,
    pub message: String,
}

/// The result of one command.
pub(super) type Res<T> = Result<T, Refusal>;

/// A `CompanyError` with `code`.
pub(super) fn refuse(code: &str, message: impl Into<String>) -> Refusal {
    Refusal {
        code: Some(code.to_owned()),
        message: message.into(),
    }
}

/// A plain `Error`.
pub(super) fn plain(message: impl Into<String>) -> Refusal {
    Refusal {
        code: None,
        message: message.into(),
    }
}

impl Refusal {
    /// A port call Node may have run, whose answer the dispose cut off (`PortError::outcome_unknown`).
    pub(super) fn is_outcome_unknown(&self) -> bool {
        self.code.as_deref() == Some(crate::work_items::ports::OUTCOME_UNKNOWN)
    }
}

impl From<PortError> for Refusal {
    fn from(error: PortError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

impl From<Refusal> for RpcError {
    fn from(refusal: Refusal) -> Self {
        match refusal.code {
            Some(code) => crate::work_items::company(&code, refusal.message),
            None => RpcError::service("Error", None, refusal.message),
        }
    }
}

/// `describe(error)`: a short text of an error for a reason line.
pub(super) fn describe(error: &PortError) -> String {
    clip(&error.message, 200)
}

/// The refusal a text check gives.
pub(super) fn text_refusal(refusal: TextRefusal) -> Refusal {
    match refusal {
        TextRefusal::EmptyText => refuse("empty_text", msg::EMPTY_TEXT),
        TextRefusal::PromptTooLarge => refuse("prompt_too_large", msg::PROMPT_TOO_LARGE),
    }
}

/// The refusal a wait list check gives.
pub(super) fn depends_refusal(refusal: DependsOnRefusal) -> Refusal {
    let text = match refusal {
        DependsOnRefusal::TooMany => "Việc chỉ chờ tối đa 10 việc khác.",
        DependsOnRefusal::Duplicate => "Danh sách chờ có việc bị lặp.",
        DependsOnRefusal::SelfWait => "Việc không thể chờ chính nó.",
        DependsOnRefusal::Unknown => "Có việc trong danh sách chờ không còn trên bảng.",
        DependsOnRefusal::Cycle => "Danh sách chờ này tạo thành vòng lặp giữa các việc.",
    };
    refuse("dependency_invalid", text)
}

/// The save of a command failed (`flush`).
pub(super) fn save_failed() -> Refusal {
    refuse(
        "company_command_failed",
        "Không lưu được việc. Thử lại sau.",
    )
}

/// Why a queued item cannot be cancelled: the open items that still wait for it, by #n.
pub(super) fn awaited_message(sequences: &[i64]) -> String {
    let names: Vec<String> = sequences
        .iter()
        .map(|sequence| format!("#{sequence}"))
        .collect();
    format!(
        "Không huỷ được: {} đang chờ việc này. Hãy bỏ việc này khỏi danh sách chờ của các việc đó trước.",
        names.join(", ")
    )
}

/// Vietnamese refusals the board shows.
pub(super) mod msg {
    pub const NOT_FOUND: &str = "Không tìm thấy việc đó.";
    pub const BUSY: &str = "Agent đang làm việc này. Chờ agent xong rồi mới thao tác.";
    pub const STATUS: &str = "Việc đang ở trạng thái này nên không thực hiện được.";
    pub const HERDR_UNAVAILABLE: &str = "herdr chưa kết nối nên chưa giao được cho pane này.";
    pub const PANE_UNKNOWN: &str = "Pane herdr đó không còn trong danh sách.";
    pub const SESSION_UNKNOWN: &str = "Phiên omp đó không còn trên bảng.";
    pub const ASSIGNEE_INVALID: &str = "Người nhận việc không hợp lệ.";
    pub const ROLE_INVALID: &str = "Mô tả vai trò quá dài.";
    pub const ITEM_ROLE_INVALID: &str = "Vai không hợp lệ.";
    pub const REPO_INVALID: &str = "Repo đó không nằm trong thư mục này.";
    pub const AREAS_INVALID: &str = "Vùng code tối đa 8 mục, mỗi mục tối đa 120 ký tự.";
    pub const AGENT_UNKNOWN: &str = "Subagent omp đó không có trong danh sách.";
    pub const SETTINGS_INVALID: &str = "Cài đặt đội không hợp lệ.";
    pub const EMPTY_TEXT: &str = "Nội dung việc không được để trống.";
    pub const PROMPT_TOO_LARGE: &str = "Nội dung việc vượt quá giới hạn.";
    pub const DONE: &str = "Việc đã xong.";
    pub const PRIORITY_INVALID: &str = "Độ ưu tiên phải từ P0 đến P3.";
    pub const ACCEPTANCE_TOO_LONG: &str = "Tiêu chí xong quá dài.";
    pub const BAD_ROW: &str = "Việc chờ trong đề xuất không hợp lệ.";
    pub const NO_WORKTREE: &str = "Việc này không có worktree đã xong để dọn.";
    pub const WORKTREE_IN_USE: &str =
        "Một phiên đang làm trong worktree này. Đậu hoặc đóng phiên đó trước.";
    pub const WORKTREE_DIRTY: &str = "Worktree còn thay đổi chưa commit nên chưa dọn.";
    pub const WORKTREE_UNMERGED: &str =
        "Nhánh của worktree chưa merge vào origin/main nên chưa dọn.";
    pub const WORKTREE_REMOVED: &str = "Đã dọn worktree.";
    pub const WORKTREE_MAKING: &str = "Đang tạo worktree riêng cho việc này (fetch, checkout, script chuẩn bị); repo lớn có thể mất vài phút. Việc sẽ tự gửi khi xong.";
    pub const INVALID_ITEM: &str = "Thông tin việc không hợp lệ.";
    pub const REQUEST_ID: &str = "Cần có requestId.";
}
