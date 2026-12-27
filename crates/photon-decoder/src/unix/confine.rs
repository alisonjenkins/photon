//! Gives up everything a decoder does not need: what is the same on every system here.

use std::fs::File;
use std::io;
use std::net::UdpSocket;
use std::ptr;

use thiserror::Error;

use super::{check, system};
use crate::decode::SoftwareDecoder;
use crate::wire::{Layers, MediaKind, SetupStep, TrackCodec};

/// What the C library calls the number of a limit.
type Resource = libc::c_int;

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

/// Memory a child gets on top of [`MediaKind::memory_budget`]: the system's allocator sets it
/// aside in large pieces that it mostly leaves unused.
const SET_ASIDE: u64 = 256 * 1024 * 1024;

/// First step: keep only standard input, output and error.
///
/// Rust opens everything close-on-exec, but the libraries Photon loads do not promise to, and
/// one leaked socket is a way out of the sandbox.
///
/// # Errors
///
/// [`ConfineError`] naming the step.
pub fn drop_inherited() -> Result<(), ConfineError> {
    system::drop_inherited().map_err(ConfineError::at(SetupStep::Descriptors))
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
    system::enter_sandbox().map_err(ConfineError::at(SetupStep::Syscalls))?;
    let layers = in_force(kind);
    system::after_trying().map_err(ConfineError::at(SetupStep::Syscalls))?;
    Ok(layers)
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
    system::limit_memory(allowance(kind))
}

/// Memory a child of `kind` may add to what it has.
const fn allowance(kind: MediaKind) -> u64 {
    kind.memory_budget().saturating_add(SET_ASIDE)
}

pub(super) fn limit(resource: Resource, to: u64) -> io::Result<()> {
    soft_limit(resource, to, to)
}

pub(super) fn soft_limit(resource: Resource, now: u64, most: u64) -> io::Result<()> {
    let limit = libc::rlimit {
        rlim_cur: number(now)?,
        rlim_max: number(most)?,
    };
    #[allow(unsafe_code, reason = "limits have no safe wrapper")]
    // SAFETY: borrows a structure that outlives the call.
    check(unsafe { libc::setrlimit(resource, &raw const limit) }).map(drop)
}

/// As the system takes it, which is signed on FreeBSD.
#[allow(
    clippy::unnecessary_fallible_conversions,
    clippy::useless_conversion,
    reason = "not the same type everywhere"
)]
fn number(limit: u64) -> io::Result<libc::rlim_t> {
    libc::rlim_t::try_from(limit).map_err(io::Error::other)
}

/// What confines this process, found out by trying.
fn in_force(kind: MediaKind) -> Layers {
    let mut layers = Layers::default();
    if is_refused(File::open("/").err()) && is_refused(std::fs::metadata("/").err()) {
        layers = layers.with(Layers::FILES);
    }
    if is_refused(UdpSocket::bind("127.0.0.1:0").err()) {
        layers = layers.with(Layers::NETWORK);
    }
    // No rule about files or the network covers this one.
    if is_refused(system::try_another_call().err()) {
        layers = layers.with(Layers::SYSCALLS);
    }
    if is_too_much(allowance(kind)) {
        layers = layers.with(Layers::LIMITS);
    }
    layers
}

fn is_refused(error: Option<io::Error>) -> bool {
    error
        .and_then(|error| error.raw_os_error())
        .is_some_and(|error| system::REFUSALS.contains(&error))
}

/// Whether this process cannot have `bytes` more of memory.
fn is_too_much(bytes: u64) -> bool {
    let access = libc::PROT_READ | libc::PROT_WRITE;
    let private = libc::MAP_PRIVATE | libc::MAP_ANON;
    let len = usize::try_from(bytes).unwrap_or(usize::MAX);
    #[allow(unsafe_code, reason = "a mapping has no safe wrapper")]
    // SAFETY: a new mapping at an address the system picks, which is never touched. It is there
    // only if this process is not confined, and then it ends.
    let hoard = unsafe { libc::mmap(ptr::null_mut(), len, access, private, -1, 0) };
    hoard == libc::MAP_FAILED
}
