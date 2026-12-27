//! macOS: a child that puts itself in the system's sandbox, with a list of allowed system
//! calls, reached over a socket and a piece of shared memory.
//!
//! The child is a small program of its own, `photon-decoder`, which has to lie next to
//! Photon's. It loads none of the frameworks Photon does, and what Photon is signed to be
//! allowed (camera, microphone) is not its.

pub mod child;
pub mod confine;
mod memory;
mod sandbox;

pub use sandbox::MacSandbox;

use std::io;

/// What a call came to that has just returned `result`.
fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}
