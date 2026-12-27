//! macOS, OpenBSD and FreeBSD: a child that confines itself the way its system allows, reached
//! over a socket and a piece of shared memory.
//!
//! The child is a small program of its own, `photon-decoder`, which has to lie next to
//! Photon's. It loads none of the libraries for windows, sound and cameras that Photon does,
//! and on macOS what Photon is signed to be allowed is not its.

pub mod child;
pub mod confine;
mod memory;
mod sandbox;

#[cfg(target_os = "freebsd")]
mod freebsd;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "openbsd")]
mod openbsd;

#[cfg(target_os = "freebsd")]
use freebsd as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(target_os = "openbsd")]
use openbsd as system;

pub use sandbox::UnixSandbox;

use std::io;

/// What a call came to that has just returned `result`.
fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}
