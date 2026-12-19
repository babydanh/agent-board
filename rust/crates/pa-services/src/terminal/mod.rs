//! The `terminal` slice: the legacy terminal (`PtySessionManager`) (task 3.5a, design §12b.4.5).
//! Placeholder from task 3.0b: it serves nothing until its lane ports it, and
//! Node refuses the token with `rust_service_not_ported` until then.

use pa_rpc::Registry;

use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "terminal";

/// Adds this slice's service to `registry` (the one registration path);
/// the placeholder adds nothing.
#[must_use]
pub fn register(registry: Registry, _handles: &mut SliceHandles) -> Registry {
    registry
}
