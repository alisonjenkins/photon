//! Closing what the child inherited.

use std::io;

/// Close every descriptor above standard error.
///
/// Rust opens everything close-on-exec, but the C libraries Photon loads (audio, graphics,
/// window system) do not promise to, and one leaked socket is a way out of the sandbox.
///
/// # Errors
///
/// The system's error, `ENOSYS` before Linux 5.9.
#[allow(unsafe_code, reason = "close_range has no safe wrapper")]
pub(super) fn close_inherited() -> io::Result<()> {
    // SAFETY: called first thing in the child, on its only thread, before any code here has
    // opened a descriptor, so nothing in this process owns one that this closes. The
    // arguments are plain integers.
    let result = unsafe { libc::syscall(libc::SYS_close_range, 3_u32, u32::MAX, 0_u32) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
