//! macOS: the system's sandbox (`sandbox_init`), with a list of allowed system calls.

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::RawFd;
use std::ptr;

use super::check;
use super::confine::{limit, soft_limit};

/// How this system says no.
pub const REFUSALS: [i32; 1] = [libc::EPERM];

/// The system calls a confined child may make, from `bsd/kern/syscalls.master`. None of them
/// opens anything. The rest fail.
const CALLS: [u32; 15] = [
    1,   // exit
    3,   // read
    396, // read_nocancel
    4,   // write
    397, // write_nocancel
    73,  // munmap
    197, // mmap
    75,  // madvise
    48,  // sigprocmask
    329, // __pthread_sigmask
    328, // __pthread_kill, which `abort` uses and which reaches only its own threads
    83,  // setitimer, for `alarm`
    116, // gettimeofday
    500, // getentropy
    521, // abort_with_payload
];

/// The same for calls to the Mach part of the system, from `osfmk/kern/syscall_sw.c`: memory
/// and time. Sending a message is not among them, so no service can be asked for anything.
const MACH_CALLS: [u32; 6] = [
    10, // _kernelrpc_mach_vm_allocate_trap
    11, // _kernelrpc_mach_vm_purgable_control_trap
    12, // _kernelrpc_mach_vm_deallocate_trap
    15, // _kernelrpc_mach_vm_map_trap
    28, // task_self_trap
    89, // mach_timebase_info_trap
];

pub fn drop_inherited() -> io::Result<()> {
    for descriptor in open_descriptors()? {
        #[allow(unsafe_code, reason = "closes descriptors that nobody owns")]
        // SAFETY: called first thing in the child, before any code here has opened one, so
        // nothing in this process owns it. The one the list was read through is closed already,
        // and closing that again fails and does nothing else.
        unsafe {
            libc::close(descriptor);
        }
    }
    let left = open_descriptors()?;
    // The one the list is read through is always on it.
    if left.len() > 1 {
        return Err(io::Error::other(format!("{left:?} stay open")));
    }
    Ok(())
}

/// Those above standard error.
fn open_descriptors() -> io::Result<Vec<RawFd>> {
    let mut descriptors = Vec::new();
    for entry in std::fs::read_dir("/dev/fd")? {
        let descriptor = entry?
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok());
        descriptors.extend(descriptor.filter(|descriptor: &RawFd| *descriptor > 2));
    }
    Ok(descriptors)
}

pub fn limit_memory(allowance: u64) -> io::Result<()> {
    limit(libc::RLIMIT_AS, address_space().saturating_add(allowance))
}

/// How much of the address space is taken, to a mebibyte. No call tells the number the limit
/// is compared with, but a limit below it is refused.
fn address_space() -> u64 {
    const STEP: u64 = 1024 * 1024;
    let (mut refused, mut taken) = (0_u64, 1_u64 << 48);
    while taken.saturating_sub(refused) > STEP {
        let middle = refused.midpoint(taken);
        if soft_limit(libc::RLIMIT_AS, middle, libc::RLIM_INFINITY).is_ok() {
            taken = middle;
        } else {
            refused = middle;
        }
    }
    taken
}

/// Nothing is allowed that is not listed, neither what the system has names for (files,
/// network, other programs, services) nor the calls themselves.
///
/// `default` leaves out looking at other processes, the system's settings and making code,
/// which each need a rule. Without `disable-syscall-inference` the system adds calls to the
/// list that it thinks go with the rest.
fn profile() -> String {
    let list = |numbers: &[u32]| {
        let numbers: Vec<String> = numbers.iter().map(u32::to_string).collect();
        numbers.join(" ")
    };
    format!(
        "(version 1)\n\
         (deny default)\n\
         (deny process-info*)\n\
         (deny sysctl*)\n\
         (deny dynamic-code-generation)\n\
         (disable-syscall-inference)\n\
         (deny syscall-mig)\n\
         (deny syscall-unix)\n\
         (allow syscall-unix (syscall-number {}))\n\
         (deny syscall-mach)\n\
         (allow syscall-mach (machtrap-number {}))\n",
        list(&CALLS),
        list(&MACH_CALLS),
    )
}

pub fn enter_sandbox() -> io::Result<()> {
    #[allow(unsafe_code, reason = "the sandbox has no safe wrapper")]
    // Documented as deprecated for years, and what browsers confine their children with.
    // `flags` 0 means that the text is a profile and not the name of one.
    unsafe extern "C" {
        fn sandbox_init(
            profile: *const libc::c_char,
            flags: u64,
            error: *mut *mut libc::c_char,
        ) -> libc::c_int;
    }
    let profile = CString::new(profile())?;
    let mut error = ptr::null_mut();
    #[allow(unsafe_code, reason = "the sandbox has no safe wrapper")]
    // SAFETY: the text ends in zero and outlives the call. What `error` points to afterwards is
    // text that ends in zero too, and is never freed: the child exits with it.
    let message = unsafe {
        if sandbox_init(profile.as_ptr(), 0, &raw mut error) == 0 {
            return Ok(());
        }
        if error.is_null() {
            return Err(io::Error::last_os_error());
        }
        CStr::from_ptr(error).to_string_lossy().into_owned()
    };
    Err(io::Error::other(message))
}

/// Nothing is left to do.
#[allow(clippy::unnecessary_wraps, reason = "elsewhere it can fail")]
pub const fn after_trying() -> io::Result<()> {
    Ok(())
}

pub fn try_another_call() -> io::Result<()> {
    #[allow(unsafe_code, reason = "a call whose effect is wanted, or its absence")]
    // SAFETY: a second descriptor that nobody else learns of.
    check(unsafe { libc::dup(0) }).map(drop)
}
