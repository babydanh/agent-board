//! What a call takes from the heap on the current test thread, so a test can bound its copies.
//! `pa-services` includes this file in its own tests.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
    static FREED: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

fn count(allocated: usize, freed: usize) {
    // A thread being torn down has no counters left; nothing there is measured.
    let _ = ALLOCATED.try_with(|total| total.set(total.get() + allocated));
    let _ = FREED.try_with(|total| total.set(total.get() + freed));
}

#[expect(unsafe_code, reason = "a global allocator is an unsafe trait")]
// SAFETY: every call is passed unchanged to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), 0);
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(0, layout.size());
        // SAFETY: `ptr` came from `System` with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size, layout.size());
        // SAFETY: `ptr` came from `System` with this layout.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static PROBE: Counting = Counting;

/// Runs `run`; with its value come the bytes it allocated on this thread (freed or not) and the
/// bytes it left allocated.
pub(crate) fn heap_of<T>(run: impl FnOnce() -> T) -> (T, usize, usize) {
    let before = (ALLOCATED.with(Cell::get), FREED.with(Cell::get));
    let value = run();
    let allocated = ALLOCATED.with(Cell::get) - before.0;
    let freed = FREED.with(Cell::get) - before.1;
    (value, allocated, allocated.saturating_sub(freed))
}
