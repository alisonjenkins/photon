//! Keeping glibc's `malloc` from holding memory the program has freed.
//!
//! glibc gives threads heaps of their own ("arenas"), up to eight per core, and keeps what is
//! freed into them for the next allocation instead of handing it back. A call's threads fill
//! about thirty of them with codec state and pictures; after the call that memory is free, but
//! it still counts as Photon's. [`cap_arenas`] keeps the heaps few, and [`release_soon`] hands
//! the free pages back once a call is over, and when the user leaves the computer: the pictures
//! they looked at leave the same behind.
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

/// How long after a call ends its memory is released: the media threads drop their codecs and
/// the last pictures just after the leave returns.
const SETTLE: Duration = Duration::from_secs(2);

/// Limit `malloc` to [`ARENAS`] arenas. Call it first in `main`: arenas that exist stay.
///
/// Returns whether the limit was taken.
#[must_use]
pub fn cap_arenas() -> bool {
    sys::cap_arenas(ARENAS)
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

    pub fn cap_arenas(most: u8) -> bool {
        // SAFETY: `mallopt` takes two integers by value and only changes allocator settings,
        // under the allocator's own lock.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, libc::c_int::from(most)) == 1 }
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

    pub const fn cap_arenas(_: u8) -> bool {
        false
    }

    pub const fn release_free() -> bool {
        false
    }

    pub const fn in_use_bytes() -> Option<u64> {
        None
    }
}
