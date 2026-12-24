//! At most one dialog of a kind on the screen: every one more is a window more in Alt+Tab.

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether a dialog of one kind is on the screen.
pub struct OneDialog(AtomicBool);

/// The dialog on the screen; dropping it makes room for the next.
pub struct Shown(&'static OneDialog);

impl OneDialog {
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// The right to show one; `None` while another is there.
    pub fn claim(&'static self) -> Option<Shown> {
        (!self.0.swap(true, Ordering::AcqRel)).then(|| Shown(self))
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.0.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_dialog_shows_only_once_the_first_is_closed() {
        static DIALOG: OneDialog = OneDialog::new();
        let first = DIALOG.claim();
        assert!(first.is_some());
        assert!(DIALOG.claim().is_none());
        // The refused one must not have made room.
        assert!(DIALOG.claim().is_none());
        drop(first);
        assert!(DIALOG.claim().is_some());
    }
}
