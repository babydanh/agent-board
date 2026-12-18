//! The failures the usage reader reports: `CompanyError` with Node's codes.

use pa_rpc::RpcError;

use super::redact::{MESSAGE_MAX_LEN, redact_quota_text};

/// The error class Node rebuilds these failures into.
const ERROR_CLASS: &str = "CompanyError";

/// `UsageFailureCode` of `usagePage.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Code {
    /// Nothing could be read here (no OMP command, no stats.db).
    Unavailable,
    /// A read ran and failed.
    ReadFailed,
    /// The data was not the documented shape.
    PayloadInvalid,
}

impl Code {
    /// The wire code.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Unavailable => "usage_unavailable",
            Self::ReadFailed => "usage_read_failed",
            Self::PayloadInvalid => "usage_payload_invalid",
        }
    }
}

/// A failure the board shows by `code`; the text is Vietnamese.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UsageError {
    pub(crate) code: Code,
    pub(crate) message: String,
}

impl UsageError {
    /// A failure whose message is shown as it is.
    pub(crate) fn plain(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<UsageError> for RpcError {
    fn from(error: UsageError) -> Self {
        Self::service(ERROR_CLASS, Some(error.code.as_str()), error.message)
    }
}

/// `usageFailure`: a failure whose message went through `redactQuotaText`.
pub(crate) fn usage_failure(code: Code, message: &str) -> UsageError {
    UsageError::plain(code, redact_quota_text(message, MESSAGE_MAX_LEN))
}

/// `readFailed`.
pub(crate) fn read_failed(detail: &str) -> UsageError {
    usage_failure(
        Code::ReadFailed,
        &format!("Không đọc được dữ liệu sử dụng token: {detail}"),
    )
}

/// `invalidPayload`.
pub(crate) fn invalid_payload(place: &str, detail: &str) -> UsageError {
    usage_failure(
        Code::PayloadInvalid,
        &format!("Dữ liệu sử dụng token không đúng định dạng tại {place}: {detail}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_failed_should_carry_the_vietnamese_prefix() {
        let error = read_failed("boom");
        assert_eq!(error.code, Code::ReadFailed);
        assert_eq!(error.message, "Không đọc được dữ liệu sử dụng token: boom");
    }

    #[test]
    fn invalid_payload_should_name_the_place() {
        assert_eq!(
            invalid_payload("usage history", "x").message,
            "Dữ liệu sử dụng token không đúng định dạng tại usage history: x"
        );
    }

    #[test]
    fn usage_failure_should_redact_the_message() {
        let error = usage_failure(Code::ReadFailed, "key sk-abcdefgh12345");
        assert_eq!(error.message, "key [redacted]");
    }

    #[test]
    fn a_failure_should_reach_the_wire_as_a_company_error_with_its_code() {
        let wire = RpcError::from(UsageError::plain(Code::Unavailable, "m"));
        assert_eq!(
            wire,
            RpcError::service("CompanyError", Some("usage_unavailable"), "m")
        );
    }
}
