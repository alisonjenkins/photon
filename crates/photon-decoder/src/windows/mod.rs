//! Windows: a child that is started inside an `AppContainer` and a job object, reached over a
//! named pipe and a piece of shared memory.
//!
//! The child is a small program of its own, `photon-decoder.exe`, which has to lie next to
//! Photon's. Photon's own executable cannot be started again as on Linux: it needs the
//! windowing part of the system from its first instruction, and that is refused to a decoder.

pub mod child;
pub mod confine;
mod memory;
mod pipe;
mod sandbox;
mod start;

pub use sandbox::WindowsSandbox;

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::core::BOOL;

// `windows-sys` and not `windows`, whose errors need a system library that needs the windowing
// part of the system, without which the child has to start.

/// For a call that borrows the handle.
fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle()
}

/// Take over what a call that makes a handle returned.
///
/// # Safety
///
/// Nobody else may own `handle`.
#[allow(unsafe_code, reason = "a handle from the system is only a number")]
unsafe fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it is a handle, and the caller says that it is nobody else's.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// What a call came to that has just returned `result`.
fn check(result: BOOL) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `text` as the system takes it, with a zero at the end.
fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
