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
#[cfg(target_os = "linux")]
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

/// Close every descriptor above standard error, one at a time from the list of them.
///
/// Android's filter for apps ends a process that makes a call it does not know, and older
/// versions do not know `close_range`.
///
/// # Errors
///
/// The system's error if the open descriptors cannot be listed.
#[cfg(target_os = "android")]
#[allow(unsafe_code, reason = "closing a bare number has no safe wrapper")]
pub(super) fn close_inherited() -> io::Result<()> {
    let mut open = Vec::new();
    for entry in std::fs::read_dir("/proc/self/fd")? {
        let name = entry?.file_name();
        let number = name.to_str().and_then(|name| name.parse::<libc::c_int>().ok());
        open.push(number.ok_or_else(|| io::Error::other("an unreadable descriptor number"))?);
    }
    for descriptor in open.into_iter().filter(|descriptor| *descriptor > 2) {
        // SAFETY: called first thing in the child, on its only thread, so nothing in this
        // process owns one of these. The list's own descriptor is closed already, which the
        // call just reports. The call itself, not `close`, so that bionic's record of who
        // owns what does not end the process over an inherited one.
        unsafe { libc::syscall(libc::SYS_close, descriptor) };
    }
    Ok(())
}
