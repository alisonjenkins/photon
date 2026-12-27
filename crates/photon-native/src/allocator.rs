//! Keeping glibc's `malloc` from holding memory the program has freed.
//!
//! glibc gives threads heaps of their own ("arenas"), up to eight per core, and keeps what is
//! freed into them for the next allocation instead of handing it back. A call's threads fill
//! about thirty of them with codec state and pictures; after the call that memory is free, but
//! it still counts as Photon's. [`limit_kept`] keeps the heaps few and what is free at the end
//! of each small, and [`release_soon`] hands the free pages back once a call is over, and when the
//! user leaves the computer: the pictures they looked at leave the same behind.
//!
//! Only glibc has these calls. Everywhere else the functions do nothing.
#![cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    allow(
        clippy::missing_const_for_fn,
        reason = "only the glibc bodies call out of Rust"
    )
)]

use std::time::Duration;

/// How many arenas `malloc` may use. A thread takes one by turns, and small allocations come
/// from a per-thread cache first, so a few serve every thread.
pub const ARENAS: u8 = 4;

/// How much may stay free at the end of a heap before `malloc` hands it back.
///
/// Left alone, glibc raises this to twice the largest block the program has freed, up to 64 MiB.
/// It holds for each arena, and [`release_free`] does not reach the end of any but the main one.
/// So one large picture lets every arena keep many MiB for the rest of the run.
const KEPT_AT_END: i32 = 4 << 20;

/// From what size a block gets a mapping of its own, given back when it is freed: the most glibc
/// takes, and what it raises this to by itself. A video picture must stay below it, or each one
/// would be mapped, faulted in and unmapped again.
const OWN_MAPPING: i32 = 32 << 20;

/// How long after a call ends its memory is released: the media threads drop their codecs and
/// the last pictures just after the leave returns.
const SETTLE: Duration = Duration::from_secs(2);

/// Limit what `malloc` keeps: to [`ARENAS`] arenas, each with little free at its end. Call it
/// first in `main`: arenas that exist stay.
///
/// Returns whether every limit was taken.
#[must_use]
pub fn limit_kept() -> bool {
    sys::limit_kept(ARENAS, KEPT_AT_END, OWN_MAPPING)
}

/// Hand every free page of the heap back to the system. Returns whether any was.
///
/// It takes each arena's lock in turn, so keep it off the UI thread.
#[must_use]
pub fn release_free() -> bool {
    sys::release_free()
}

/// Bytes the program has allocated and not freed, or `None` where `malloc` cannot say.
///
/// Well under the resident heap, `malloc` is keeping freed memory. It can also be over it: an
/// allocation counts whole here, and only the pages that were written are resident.
#[must_use]
pub fn in_use_bytes() -> Option<u64> {
    sys::in_use_bytes()
}

/// Release the free memory that a call or the pictures looked at leave behind: on a thread of its
/// own, once a call's own threads have wound down. Logs what is resident after it.
pub fn release_soon(moment: &'static str) {
    if !sys::SUPPORTED {
        return;
    }
    release_after(SETTLE, move |released| {
        tracing::debug!(released, "gave the heap's free pages back");
        crate::memory::log_breakdown(moment);
    });
}

fn release_after(wait: Duration, done: impl FnOnce(bool) + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("memory-release".to_owned())
        .spawn(move || {
            std::thread::sleep(wait);
            done(release_free());
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "no thread to release memory on; the heap keeps its free pages");
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[allow(
    unsafe_code,
    reason = "glibc's malloc controls are C; every block carries a SAFETY comment"
)]
mod sys {
    pub const SUPPORTED: bool = true;

    pub fn limit_kept(arenas: u8, at_end: libc::c_int, own_mapping: libc::c_int) -> bool {
        [
            (libc::M_ARENA_MAX, libc::c_int::from(arenas)),
            (libc::M_TRIM_THRESHOLD, at_end),
            (libc::M_MMAP_THRESHOLD, own_mapping),
        ]
        .into_iter()
        .fold(true, |taken, (setting, value)| {
            // SAFETY: `mallopt` takes two integers by value and only changes allocator settings,
            // under the allocator's own lock.
            let set = unsafe { libc::mallopt(setting, value) } == 1;
            taken && set
        })
    }

    pub fn release_free() -> bool {
        // SAFETY: `malloc_trim` takes an integer by value and is thread-safe; it only returns
        // pages that hold no live allocation.
        unsafe { libc::malloc_trim(0) == 1 }
    }

    pub fn in_use_bytes() -> Option<u64> {
        // SAFETY: `mallinfo2` takes nothing, returns a plain struct by value and takes each
        // arena's lock while it reads it.
        let info = unsafe { libc::mallinfo2() };
        u64::try_from(info.uordblks.saturating_add(info.hblkhd)).ok()
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod sys {
    pub const SUPPORTED: bool = false;

    pub const fn limit_kept(_: u8, _: i32, _: i32) -> bool {
        false
    }

    pub const fn release_free() -> bool {
        false
    }

    pub const fn in_use_bytes() -> Option<u64> {
        None
    }
}
