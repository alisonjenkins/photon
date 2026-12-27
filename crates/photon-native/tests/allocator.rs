//! What the heap keeps after a call-like burst of threads. A binary of its own: the arena
//! limit and the heap it measures belong to the whole process, so there is one test.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![allow(clippy::expect_used, reason = "a test that panics is a failing test")]
#![allow(
    clippy::needless_collect,
    reason = "every thread must start before the first is joined"
)]

use std::sync::Arc;
use std::sync::Barrier;

use photon_native::allocator;
use photon_native::memory;

const THREADS: usize = 32;
/// Below glibc's `mmap` threshold, so each piece comes from an arena.
const PIECE: usize = 64 * 1024;
const PIECES: usize = 32;
/// All the pieces of every thread, in KiB.
const BURST_KIB: u64 = 32 * 32 * 64;

fn heap_kib() -> u64 {
    memory::breakdown().expect("smaps is readable").heap_kib
}

fn in_use_kib() -> u64 {
    allocator::in_use_bytes().expect("glibc says what is in use") / 1024
}

/// Heaps outside the main one: their regions start on a 64 MiB boundary.
fn arenas() -> usize {
    std::fs::read_to_string("/proc/self/smaps")
        .expect("smaps is readable")
        .lines()
        .filter_map(|line| line.split_once('-'))
        .filter_map(|(start, _)| u64::from_str_radix(start, 16).ok())
        .filter(|start| start.is_multiple_of(64 << 20))
        .count()
}

#[test]
fn a_burst_of_threads_leaves_few_arenas_and_its_memory_goes_back() {
    assert!(allocator::limit_kept(), "glibc takes the limits");
    let before = in_use_kib();
    let full = Arc::new(Barrier::new(THREADS + 1));
    let measured = Arc::new(Barrier::new(THREADS + 1));
    let empty = Arc::new(Barrier::new(THREADS + 1));
    let threads: Vec<_> = (0..THREADS)
        .map(|_| {
            let (full, empty) = (Arc::clone(&full), Arc::clone(&empty));
            let measured = Arc::clone(&measured);
            std::thread::spawn(move || {
                let mut pieces: Vec<Vec<u8>> = (0..PIECES)
                    .map(|_| std::hint::black_box(vec![1; PIECE]))
                    .collect();
                // Holds the top of the arena, as a long-lived thread's allocations do.
                let last = pieces.pop();
                full.wait();
                measured.wait();
                drop(pieces);
                empty.wait();
                last
            })
        })
        .collect();
    full.wait();
    let held = in_use_kib().saturating_sub(before);
    assert!(
        held >= BURST_KIB * 9 / 10,
        "{held} KiB in use of {BURST_KIB}"
    );
    assert!(
        arenas() <= usize::from(allocator::ARENAS),
        "{} arenas for {THREADS} threads",
        arenas()
    );
    measured.wait();
    empty.wait();
    let kept: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().expect("the thread ran"))
        .collect();

    let resident = heap_kib();
    assert!(
        allocator::release_free(),
        "there was free memory to give back"
    );

    let released = resident.saturating_sub(heap_kib());
    assert!(
        released >= BURST_KIB / 2,
        "only {released} KiB of {BURST_KIB} went back"
    );
    drop(kept);
}
