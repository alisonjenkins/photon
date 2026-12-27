//! Gives up everything a decoder does not need.

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::net::UdpSocket;
use std::os::fd::RawFd;
use std::ptr;

use thiserror::Error;

use super::check;
use crate::decode::SoftwareDecoder;
use crate::wire::{Layers, MediaKind, SetupStep, TrackCodec};

/// Why the child is not confined. It must exit without reading a packet.
#[derive(Debug, Error)]
#[error("{step:?} failed")]
pub struct ConfineError {
    pub step: SetupStep,
    #[source]
    pub source: io::Error,
}

impl ConfineError {
    pub(super) fn at(step: SetupStep) -> impl Fn(io::Error) -> Self {
        move |source| Self { step, source }
    }
}

/// Address space a child gets on top of [`MediaKind::memory_budget`]: the system's allocator
/// sets it aside in large pieces that it mostly leaves unused.
const SET_ASIDE: u64 = 256 * 1024 * 1024;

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

/// First step: keep only standard input, output and error.
///
/// Rust opens everything close-on-exec, but the libraries Photon loads do not promise to, and
/// one leaked socket is a way out of the sandbox.
///
/// # Errors
///
/// [`ConfineError`] naming the step.
pub fn drop_inherited() -> Result<(), ConfineError> {
    let failed = ConfineError::at(SetupStep::Descriptors);
    for descriptor in open_descriptors().map_err(&failed)? {
        #[allow(unsafe_code, reason = "closes descriptors that nobody owns")]
        // SAFETY: called first thing in the child, before any code here has opened one, so
        // nothing in this process owns it. The one the list was read through is closed already,
        // and closing that again fails and does nothing else.
        unsafe {
            libc::close(descriptor);
        }
    }
    let left = open_descriptors().map_err(&failed)?;
    // The one the list is read through is always on it.
    if left.len() > 1 {
        return Err(failed(io::Error::other(format!("{left:?} stay open"))));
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

/// Last step: from here on this process can decode, answer, and nothing else.
///
/// Everything the child needs must be open already.
///
/// # Errors
///
/// [`ConfineError`] naming the step. Steps already taken are not undone.
pub fn confine(kind: MediaKind) -> Result<Layers, ConfineError> {
    warm_up(kind);
    limit_resources(kind).map_err(ConfineError::at(SetupStep::Limits))?;
    enter_sandbox().map_err(ConfineError::at(SetupStep::Syscalls))?;
    Ok(in_force(kind))
}

/// The codec libraries ask the system once what the processor can do, which they cannot later.
/// None of them has seen a byte of anyone's.
fn warm_up(kind: MediaKind) {
    let codecs: &[TrackCodec] = if kind.is_video() {
        &[TrackCodec::Vp8, TrackCodec::Vp9, TrackCodec::H264]
    } else {
        &[TrackCodec::Opus]
    };
    for codec in codecs {
        // One that does not start here will not later, and says so then.
        drop(SoftwareDecoder::new(*codec));
    }
}

fn limit_resources(kind: MediaKind) -> io::Result<()> {
    for resource in [libc::RLIMIT_CORE, libc::RLIMIT_FSIZE] {
        limit(resource, 0)?;
    }
    let used = address_space();
    limit(
        libc::RLIMIT_AS,
        used.saturating_add(kind.memory_budget())
            .saturating_add(SET_ASIDE),
    )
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

fn limit(resource: libc::c_int, to: u64) -> io::Result<()> {
    soft_limit(resource, to, to)
}

fn soft_limit(resource: libc::c_int, now: u64, most: u64) -> io::Result<()> {
    let limit = libc::rlimit {
        rlim_cur: now,
        rlim_max: most,
    };
    #[allow(unsafe_code, reason = "limits have no safe wrapper")]
    // SAFETY: borrows a structure that outlives the call.
    check(unsafe { libc::setrlimit(resource, &raw const limit) }).map(drop)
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

fn enter_sandbox() -> io::Result<()> {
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

/// What confines this process, found out by trying.
fn in_force(kind: MediaKind) -> Layers {
    let mut layers = Layers::default();
    if is_refused(File::open("/").err()) && is_refused(std::env::current_dir().err()) {
        layers = layers.with(Layers::FILES);
    }
    if is_refused(UdpSocket::bind("127.0.0.1:0").err()) {
        layers = layers.with(Layers::NETWORK);
    }
    #[allow(unsafe_code, reason = "calls whose effect is wanted, or its absence")]
    // SAFETY: a second descriptor that nobody else learns of, and a new mapping at an address
    // the system picks, which is never touched. Both only if this process is not confined, and
    // then it ends.
    let (duplicate, hoard) = unsafe {
        let duplicate = check(libc::dup(0)).err();
        let len = usize::try_from(kind.memory_budget().saturating_add(SET_ASIDE));
        let hoard = libc::mmap(
            ptr::null_mut(),
            len.unwrap_or(usize::MAX),
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        );
        (duplicate, hoard)
    };
    // No rule about files or the network covers this one.
    if is_refused(duplicate) {
        layers = layers.with(Layers::SYSCALLS);
    }
    if hoard == libc::MAP_FAILED {
        layers = layers.with(Layers::LIMITS);
    }
    layers
}

fn is_refused(error: Option<io::Error>) -> bool {
    error.is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}
