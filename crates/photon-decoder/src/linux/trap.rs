//! Saying which system call the graphics driver was stopped at.
//!
//! What a driver asks of the system changes with its version, so a call off the list must
//! read as "allow this", not as an unexplained crash (spec 010, "Knowing why the VAAPI child
//! died"). The filter raises a signal instead of making the call, and the handler here names
//! it to Photon and ends the child. A thread that blocks the signal is killed by the kernel.

use std::io;
use std::os::fd::{AsRawFd as _, BorrowedFd};
use std::sync::atomic::{AtomicI32, Ordering};

use crate::wire::Reply;

/// How a child ends that named the call it was stopped at.
pub(super) const EXIT_CODE: i32 = 31;

/// Where to say it: the socket to Photon, which stays open for as long as the child runs.
static SOCKET: AtomicI32 = AtomicI32::new(-1);

/// Name forbidden calls on `socket` from now on.
///
/// # Errors
///
/// The system's error if the handler cannot be installed.
#[allow(
    unsafe_code,
    clippy::as_conversions,
    reason = "a signal handler has no safe form, and C takes its address as a number"
)]
pub(super) fn report_on(socket: BorrowedFd<'_>) -> io::Result<()> {
    SOCKET.store(socket.as_raw_fd(), Ordering::Relaxed);
    let handler: extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) = on_trap;
    // SAFETY: all zeroes is a valid `sigaction`: no flags, an empty mask, no restorer. The
    // handler has the signature `SA_SIGINFO` asks for and calls only async-signal-safe
    // functions. The pointers are to a live value and null, which means "do not tell".
    let result = unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler as libc::sighandler_t;
        action.sa_flags = libc::SA_SIGINFO;
        libc::sigaction(libc::SIGSYS, &raw const action, std::ptr::null_mut())
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[allow(unsafe_code, reason = "reads what the kernel hands a signal handler")]
extern "C" fn on_trap(
    _signal: libc::c_int,
    _info: *mut libc::siginfo_t,
    context: *mut libc::c_void,
) {
    // SAFETY: with `SA_SIGINFO` the kernel passes a `ucontext_t` that lives until the handler
    // returns, which it never does. `send` and `_exit` are async-signal-safe, the message is
    // on this stack, and building it neither allocates nor locks.
    unsafe {
        let (call, second) = call_of(&*context.cast::<libc::ucontext_t>());
        let message = Reply::Forbidden { call, second }.to_bytes();
        libc::send(
            SOCKET.load(Ordering::Relaxed),
            message.as_ptr().cast(),
            message.len(),
            libc::MSG_NOSIGNAL,
        );
        libc::_exit(EXIT_CODE);
    }
}

/// The number of the call that was not made and its second argument, an `ioctl`'s request.
/// Seccomp puts the registers back as they were when the call was asked for.
#[cfg(target_arch = "x86_64")]
fn call_of(context: &libc::ucontext_t) -> (u32, u32) {
    let registers = &context.uc_mcontext.gregs;
    let register = |name: libc::c_int| {
        usize::try_from(name)
            .ok()
            .and_then(|at| registers.get(at))
            .map_or(u32::MAX, |&value| low_half(value.cast_unsigned()))
    };
    (register(libc::REG_RAX), register(libc::REG_RSI))
}

#[cfg(target_arch = "aarch64")]
fn call_of(context: &libc::ucontext_t) -> (u32, u32) {
    let register = |at: usize| {
        context
            .uc_mcontext
            .regs
            .get(at)
            .map_or(u32::MAX, |&value| low_half(value))
    };
    (register(8), register(1))
}

/// Call numbers and `ioctl` requests are 32 bits.
const fn low_half(value: u64) -> u32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}
