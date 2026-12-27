//! What an arena keeps at its end once a large block has been freed. A binary of its own: the
//! limits and the heap it measures belong to the whole process, so there is one test.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![allow(clippy::expect_used, reason = "a test that panics is a failing test")]

use photon_native::allocator;
use photon_native::memory;

const MIB: usize = 1024 * 1024;
/// Large enough that glibc, left alone, would let each arena keep the whole burst.
const LARGE: usize = 24 * MIB;
const PIECES: usize = 24;
/// What may still be resident of the burst, in KiB: the end an arena keeps, and some room.
const MOST_KEPT_KIB: u64 = 8 * 1024;

fn heap_kib() -> u64 {
    memory::breakdown().expect("smaps is readable").heap_kib
}

#[test]
fn an_arena_gives_its_end_back_after_a_large_block_was_freed() {
    assert!(allocator::limit_kept(), "glibc takes the limits");
    drop(std::hint::black_box(vec![1_u8; LARGE]));

    // A thread of its own, so that an arena serves it and not the main heap.
    let (before, full, after) = std::thread::spawn(|| {
        let before = heap_kib();
        let pieces: Vec<Vec<u8>> = (0..PIECES)
            .map(|_| std::hint::black_box(vec![1; MIB]))
            .collect();
        let full = heap_kib();
        drop(pieces);
        (before, full, heap_kib())
    })
    .join()
    .expect("the thread ran");

    assert!(
        full.saturating_sub(before) >= 20 * 1024,
        "the burst was resident: {before} KiB before, {full} KiB with it"
    );
    let kept = after.saturating_sub(before);
    assert!(kept <= MOST_KEPT_KIB, "{kept} KiB of the burst stayed");
}
