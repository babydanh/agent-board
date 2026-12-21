//! A command failure in Node's `companyCommandResult` shape.

use pa_domain::company::state::CompanyError;
use serde_json::{Value, json};

use crate::ingress::FALLBACK_REQUEST_ID;

/// `errorCode` + `message` of a refused or failed company command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// Node's `CompanyError.code` (or the handler's own code).
    pub code: String,
    /// The message the user sees.
    pub message: Option<String>,
}

impl Failure {
    /// A failure with a message.
    #[must_use]
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: Some(message.into()),
        }
    }

    /// Node's `fail(send, requestId, code, message)`.
    #[must_use]
    pub fn reply(&self, request_id: Option<&str>) -> Value {
        let mut reply = json!({
            "type": "companyCommandResult",
            "requestId": request_id.unwrap_or(FALLBACK_REQUEST_ID),
            "ok": false,
            "errorCode": self.code,
        });
        if let Some(message) = &self.message {
            reply["message"] = json!(message);
        }
        reply
    }
}

impl From<CompanyError> for Failure {
    fn from(error: CompanyError) -> Self {
        Self::new(error.code, error.message)
    }
}

/// Node's `ok(send, requestId)`.
#[must_use]
pub fn ok(request_id: Option<&str>) -> Value {
    json!({ "type": "companyCommandResult", "requestId": request_id.unwrap_or(FALLBACK_REQUEST_ID), "ok": true })
}
