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

/// Ask whether Photon could be sent a signal, and for memory to run code from.
///
/// The system allows the second to every program for as long as its functions may still be
/// being looked up, which it takes to be over once the first one was looked up on its first
/// call. `.cargo/config.toml` has the program linked for that; one that is not is not confined.
pub fn try_another_call() -> io::Result<()> {
    #[allow(unsafe_code, reason = "calls whose effect is wanted, or its absence")]
    // SAFETY: the first takes numbers, and signal 0 is none. The second is a new mapping at an
    // address the system picks, which is never touched.
    unsafe {
        let access = libc::PROT_READ | libc::PROT_EXEC;
        let private = libc::MAP_PRIVATE | libc::MAP_ANON;
        if libc::mmap(ptr::null_mut(), 4096, access, private, -1, 0) != libc::MAP_FAILED {
            return Ok(());
        }
        check(libc::kill(libc::getppid(), 0)).map(drop)
    }
}
