//! The board's exe asks Windows for the segment heap.

#![cfg(all(windows, target_env = "msvc"))]

/// TC-RAM-CLI-01: the classic process heap keeps what a big snapshot once took; with the same
/// code the segment heap gave it back (274 MB against 46 MB after the last socket closed).
#[test]
fn the_exe_should_carry_the_segment_heap_manifest() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_pixel-agents")).expect("exe");
    let wanted = b">SegmentHeap</heapType>";
    assert!(exe.windows(wanted.len()).any(|part| part == wanted));
}
