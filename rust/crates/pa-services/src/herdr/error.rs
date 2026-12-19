//! The failures the herdr link reports: `HerdrError` with the codes and
//! Vietnamese texts of `herdrLink.ts`, rebuilt by Node into its own class.

use pa_rpc::RpcError;

/// The error class Node rebuilds these failures into (`HerdrError`, `instanceof`-checked).
const ERROR_CLASS: &str = "HerdrError";

pub(crate) const NOT_CONNECTED_MESSAGE: &str = "Chưa kết nối tới herdr.";
pub(crate) const UNREACHABLE_MESSAGE: &str =
    "Không kết nối được tới herdr. Kiểm tra herdr đã chạy.";
pub(crate) const CLOSED_MESSAGE: &str = "Kết nối tới herdr đã đóng.";
pub(crate) const TIMEOUT_MESSAGE: &str = "herdr không phản hồi kịp thời.";
pub(crate) const INVALID_REPLY_MESSAGE: &str = "herdr trả về dữ liệu không hợp lệ.";
pub(crate) const REPLY_TOO_LARGE_MESSAGE: &str = "Phản hồi từ herdr quá lớn.";
const REJECTED_MESSAGE: &str = "herdr từ chối yêu cầu.";
pub(crate) const AGENT_NOT_FOUND_MESSAGE: &str =
    "Không tìm thấy agent ở pane này. Có thể pane đã đóng.";
const AGENT_BLOCKED_MESSAGE: &str =
    "Agent đang chờ xác nhận (blocked). Hãy xem màn hình rồi trả lời bằng phím.";
const AGENT_NOT_READY_MESSAGE: &str = "Agent trong pane chưa sẵn sàng nhận việc (agent_not_ready).";
pub(crate) const NO_NEW_PANE_MESSAGE: &str = "herdr không trả về pane của tab mới.";

/// `HerdrErrorCode` of `herdrLink.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Code {
    InvalidRequest,
    Unavailable,
    Timeout,
    Rejected,
    AgentNotFound,
    AgentBlocked,
    NotSleeping,
}

impl Code {
    /// The wire code.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::Unavailable => "herdr_unavailable",
            Self::Timeout => "herdr_timeout",
            Self::Rejected => "herdr_rejected",
            Self::AgentNotFound => "agent_not_found",
            Self::AgentBlocked => "agent_blocked",
            Self::NotSleeping => "not_sleeping",
        }
    }
}

/// A failure whose message is safe to show to the board user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HerdrError {
    pub(crate) code: Code,
    pub(crate) message: String,
    /// herdr's `agent_not_ready` (`AgentNotReadyError`): a prompt retries it.
    not_ready: bool,
}

impl HerdrError {
    pub(crate) fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            not_ready: false,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidRequest, message)
    }

    pub(crate) fn unreachable() -> Self {
        Self::new(Code::Unavailable, UNREACHABLE_MESSAGE)
    }

    pub(crate) fn closed() -> Self {
        Self::new(Code::Unavailable, CLOSED_MESSAGE)
    }

    pub(crate) fn invalid_reply() -> Self {
        Self::new(Code::Rejected, INVALID_REPLY_MESSAGE)
    }

    pub(crate) fn is_not_ready(&self) -> bool {
        self.not_ready
    }
}

impl From<HerdrError> for RpcError {
    fn from(error: HerdrError) -> Self {
        Self::service(ERROR_CLASS, Some(error.code.as_str()), error.message)
    }
}

/// `herdrRequestError`: the error a herdr reply code stands for.
pub(crate) fn request_error(code: &str) -> HerdrError {
    match code {
        "agent_not_ready" => HerdrError {
            not_ready: true,
            ..HerdrError::new(Code::Rejected, AGENT_NOT_READY_MESSAGE)
        },
        "agent_blocked" => HerdrError::new(Code::AgentBlocked, AGENT_BLOCKED_MESSAGE),
        "agent_not_found" | "pane_not_found" => {
            HerdrError::new(Code::AgentNotFound, AGENT_NOT_FOUND_MESSAGE)
        }
        "" => HerdrError::new(Code::Rejected, REJECTED_MESSAGE),
        other => HerdrError::new(Code::Rejected, format!("herdr từ chối yêu cầu ({other}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vanished_pane_should_be_agent_not_found() {
        assert_eq!(request_error("pane_not_found").code, Code::AgentNotFound);
    }

    #[test]
    fn an_unknown_code_should_be_named_in_the_refusal() {
        assert_eq!(
            request_error("workspace_not_found").message,
            "herdr từ chối yêu cầu (workspace_not_found)."
        );
    }

    #[test]
    fn agent_not_ready_should_be_retryable_and_shown_as_rejected() {
        let error = request_error("agent_not_ready");
        assert!(error.is_not_ready() && error.code == Code::Rejected);
    }

    #[test]
    fn a_failure_should_reach_the_wire_as_a_herdr_error_with_its_code() {
        let wire = RpcError::from(HerdrError::invalid("m"));
        assert_eq!(
            wire,
            RpcError::service("HerdrError", Some("invalid_request"), "m")
        );
    }
}
