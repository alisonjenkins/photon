//! OpenBSD: `pledge` and `unveil`.

use std::ffi::CStr;
use std::io;
use std::ptr;

use super::check;
use super::confine::limit;

/// How this system says no: that there is no such call, or no such file.
pub const REFUSALS: [i32; 2] = [libc::ENOSYS, libc::ENOENT];

pub fn drop_inherited() -> io::Result<()> {
    #[allow(unsafe_code, reason = "closes descriptors that nobody owns")]
    // SAFETY: called first thing in the child, before any code here has opened one, so nothing in
    // this process owns those it closes.
    let result = unsafe { libc::closefrom(3) };
    match check(result) {
        // There were none.
        Err(error) if error.raw_os_error() == Some(libc::EBADF) => Ok(()),
        result => result.map(drop),
    }
}

/// The system counts the memory a process has for itself, which is next to nothing yet.
pub fn limit_memory(allowance: u64) -> io::Result<()> {
    limit(libc::RLIMIT_DATA, allowance)
}

/// Hide every file, then promise to do no more than read, write and compute. For now a broken
/// promise is only refused, so that [`super::confine::confine`] can see that it is.
pub fn enter_sandbox() -> io::Result<()> {
    #[allow(unsafe_code, reason = "unveil has no safe wrapper")]
    // SAFETY: the strings are constants. Two null pointers end the list for good.
    unsafe {
        check(libc::unveil(c"/".as_ptr(), c"".as_ptr()))?;
        check(libc::unveil(ptr::null(), ptr::null()))?;
    }
    promise(c"stdio error")
}

/// From now on a broken promise ends the process.
pub fn after_trying() -> io::Result<()> {
    promise(c"stdio")
}

fn promise(promises: &CStr) -> io::Result<()> {
    #[allow(unsafe_code, reason = "pledge has no safe wrapper")]
    // SAFETY: the string outlives the call, and a null pointer leaves the other one alone.
    check(unsafe { libc::pledge(promises.as_ptr(), ptr::null()) }).map(drop)
}

/// Ask whether Photon could be sent a signal.
pub fn try_another_call() -> io::Result<()> {
    #[allow(unsafe_code, reason = "a call whose effect is wanted, or its absence")]
    // SAFETY: takes numbers, and signal 0 is none.
    check(unsafe { libc::kill(libc::getppid(), 0) }).map(drop)
}
