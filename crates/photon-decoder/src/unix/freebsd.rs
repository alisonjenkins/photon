//! FreeBSD: capability mode (`cap_enter`), in which nothing can be named.

use std::io;
use std::mem::MaybeUninit;

use super::check;
use super::confine::limit;

/// How this system says no.
pub const REFUSALS: [i32; 2] = [libc::ECAPMODE, libc::ENOTCAPABLE];

/// Also asks the system to end this process with Photon, and to let no other look inside it.
pub fn drop_inherited() -> io::Result<()> {
    #[allow(unsafe_code, reason = "closes descriptors that nobody owns")]
    // SAFETY: called first thing in the child, before any code here has opened one, so nothing in
    // this process owns those it closes.
    unsafe {
        libc::closefrom(3);
    }
    for (command, value) in [
        (libc::PROC_PDEATHSIG_CTL, libc::SIGKILL),
        (libc::PROC_TRACE_CTL, libc::PROC_TRACE_CTL_DISABLE),
        (libc::PROC_NO_NEW_PRIVS_CTL, libc::PROC_NO_NEW_PRIVS_ENABLE),
    ] {
        let mut value = value;
        #[allow(unsafe_code, reason = "process controls have no safe wrapper")]
        // SAFETY: each of these commands reads one number, which outlives the call. 0 is this
        // process.
        check(unsafe { libc::procctl(libc::P_PID, 0, command, (&raw mut value).cast()) })?;
    }
    Ok(())
}

/// The limit is on the whole address space, of which next to nothing is taken yet.
pub fn limit_memory(allowance: u64) -> io::Result<()> {
    limit(libc::RLIMIT_AS, allowance)
}

/// The socket is the only descriptor there is that leads anywhere, and this is the only process:
/// capability mode would let it start more, which would not end with it.
pub fn enter_sandbox() -> io::Result<()> {
    // How many the user may have, this one included. For 0 there would be no limit.
    limit(libc::RLIMIT_NPROC, 1)?;
    #[allow(unsafe_code, reason = "capabilities have no safe wrapper")]
    // SAFETY: the rights are filled in by the call that is for that, and outlive the others.
    unsafe {
        let mut rights = MaybeUninit::<libc::cap_rights_t>::uninit();
        libc::__cap_rights_init(
            0,
            rights.as_mut_ptr(),
            libc::CAP_READ,
            libc::CAP_WRITE,
            0_u64,
        );
        for descriptor in 0..=HIGHEST {
            match check(libc::cap_rights_limit(descriptor, rights.as_ptr())) {
                Err(error) if error.raw_os_error() == Some(libc::EBADF) => {}
                result => drop(result?),
            }
        }
        check(libc::cap_enter())?;
    }
    Ok(())
}

/// No descriptor is above this: three standard streams and the socket, with some to spare.
const HIGHEST: libc::c_int = 15;

/// Nothing is left to do.
#[allow(clippy::unnecessary_wraps, reason = "elsewhere it can fail")]
pub const fn after_trying() -> io::Result<()> {
    Ok(())
}

/// Ask whether Photon could be sent a signal.
pub fn try_another_call() -> io::Result<()> {
    #[allow(unsafe_code, reason = "a call whose effect is wanted, or its absence")]
    // SAFETY: takes numbers, and signal 0 is none.
    check(unsafe { libc::kill(libc::getppid(), 0) }).map(drop)
}
