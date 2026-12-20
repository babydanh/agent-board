//! What a projects operation fails with, kept apart the way the Node handler
//! tells them apart (`LibraryUserError` or any other error).

use std::io;
use std::sync::Arc;

/// A failed projects read or change.
#[derive(Debug, Clone, thiserror::Error)]
pub(crate) enum ProjectError {
    /// `LibraryUserError`: the handler shows the message as it is.
    #[error("{0}")]
    User(String),
    /// A plain `Error`: the handler answers its own generic reason instead.
    #[error("{0}")]
    Plain(String),
    /// A file read or write failed (a plain error too).
    #[error("{0}")]
    Io(Arc<io::Error>),
}

impl ProjectError {
    pub(crate) fn user(message: &str) -> Self {
        Self::User(message.to_owned())
    }

    pub(crate) fn plain(message: &str) -> Self {
        Self::Plain(message.to_owned())
    }

    /// The message a user may read as it is, when this is a user refusal.
    pub(crate) fn user_message(&self) -> Option<&str> {
        match self {
            Self::User(message) => Some(message),
            Self::Plain(_) | Self::Io(_) => None,
        }
    }
}

impl From<io::Error> for ProjectError {
    fn from(error: io::Error) -> Self {
        Self::Io(Arc::new(error))
    }
}
