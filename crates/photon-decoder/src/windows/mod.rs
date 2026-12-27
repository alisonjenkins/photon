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

use std::io;
use std::os::windows::io::{AsRawHandle as _, OwnedHandle};

use windows::Win32::Foundation::HANDLE;

/// For a call that borrows the handle.
fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// The system's error number in `error`, where it carries one.
fn system_error(error: &windows::core::Error) -> io::Error {
    const WIN32: u32 = 0x8007_0000;
    let code = error.code().0.cast_unsigned();
    if code & 0xffff_0000 == WIN32 {
        io::Error::from_raw_os_error((code & 0xffff).cast_signed())
    } else {
        io::Error::from_raw_os_error(code.cast_signed())
    }
}
