//! The `runners` slice: the claude/agy runs and leader runners (task 3.3, design §12b.4.3).
//! Placeholder from task 3.0b: it serves nothing until its lane ports it, and
//! Node refuses the token with `rust_service_not_ported` until then.

use pa_rpc::Registry;

use crate::slices::SliceHandles;

/// The slice name: RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token.
pub const NAME: &str = "runners";

/// Adds this slice's service to `registry` (the one registration path);
/// the placeholder adds nothing.
#[must_use]
pub fn register(registry: Registry, _handles: &mut SliceHandles) -> Registry {
    registry
}
