//! The error every company module raises, as Node's `CompanyError` (`server/src/company/companyError.ts`):
//! a stable machine code the board shows (`company_revision_conflict`, …) plus a message.

use std::fmt;

/// A company failure with the same `code` Node raises for the same case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyError {
    /// Stable machine code, identical to Node's `CompanyError.code`.
    pub code: &'static str,
    /// Human-readable text; not part of the contract.
    pub message: String,
}

impl CompanyError {
    /// A new error with Node's `code` and a message.
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for CompanyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CompanyError {}
