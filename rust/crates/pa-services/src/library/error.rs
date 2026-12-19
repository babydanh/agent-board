//! The error of a library request: a Vietnamese sentence the board may show, or anything else.

/// What a library operation fails with. `User` carries a sentence safe to show
/// (no paths, no command output, no secrets); every other failure is reported
/// with the generic reason, as `LibraryUserError` and other errors are in Node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LibraryError {
    /// A sentence for the user.
    User(String),
    /// Anything else; the user sees the generic reason.
    Other(String),
}

impl LibraryError {
    /// A user-visible failure.
    pub(crate) fn user(message: &str) -> Self {
        Self::User(message.to_owned())
    }

    /// A failure the user only sees as the generic reason; `detail` is for tests and logs.
    pub(crate) fn other(detail: impl std::fmt::Display) -> Self {
        Self::Other(detail.to_string())
    }
}

impl From<std::io::Error> for LibraryError {
    fn from(error: std::io::Error) -> Self {
        Self::other(error)
    }
}

impl From<serde_json::Error> for LibraryError {
    fn from(error: serde_json::Error) -> Self {
        Self::other(error)
    }
}

/// `LIBRARY_OPERATION_FAILED_REASON`.
pub(crate) const OPERATION_FAILED_REASON: &str = "Không thể hoàn thành yêu cầu Thư viện.";

/// `LIBRARY_FALLBACK_REQUEST_ID`.
pub(crate) const FALLBACK_REQUEST_ID: &str = "00000000-0000-4000-8000-000000000000";
