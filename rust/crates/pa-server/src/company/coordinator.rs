//! The coordinator runtime under `--engine rust` (`companyCoordinatorRuntime.ts`,
//! `companyRuntime.ts`): what of it the board serves, and the answer for what it does not.
//!
//! Scope: per folder (one coordinator per open folder), nothing per socket.

use pa_rpc::RpcError;

/// `owner_unavailable`: a reverse call that needs the coordinator's runtime, which this
/// engine does not run yet.
#[must_use]
pub fn reverse_unavailable(service: &str, method: &str) -> RpcError {
    RpcError::service(
        "CompanyError",
        Some("owner_unavailable"),
        format!("{service}.{method}: phiên điều phối chưa chạy trên engine rust."),
    )
}
