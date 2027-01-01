//! Decodes the audio and video other people send in a child process that can do almost
//! nothing (spec 010).
//!
//! Every decoder in use is C or C++ (libvpx, openh264, libopus) and the bytes it reads come
//! from other people. A bug in one of them must not reach the account, the keys, the files or
//! the network, so Photon starts its own executable again as a *decoder child*, which gives
//! up all of those before it reads the first packet.
//!
//! - [`decoders`]: what the rest of Photon uses, behind its decoder traits.
//! - [`host`]: Photon's side. Hands packets over, checks what comes back, and decides what
//!   happens to a stream that crashes its decoder.
//! - [`link`]: the seam an operating system implements ([`link::DecoderSandbox`],
//!   [`link::DecoderLink`]). Everything above it is shared.
//! - [`wire`]: the fixed-size messages both sides exchange. Whatever the child says is
//!   treated as hostile.
//! - `linux`, `unix` (macOS, OpenBSD and FreeBSD) and `windows`: the child on that system and how it is confined.
//!
//! H.264 is decoded on the graphics card where that is known to work, in a child of its own
//! that is allowed what the card's driver needs, and otherwise in software.
//!
//! There is no fallback to decoding in Photon's own process, on any system.

#[cfg(any(
    target_os = "android",
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
))]
mod decode;
pub mod decoders;
pub mod host;
pub mod link;
#[cfg(any(target_os = "android", target_os = "linux"))]
pub mod linux;
mod on_card;
#[cfg(any(
    target_os = "freebsd",
    target_os = "macos",
    target_os = "openbsd",
    windows
))]
mod serve;
mod spent;
mod tally;
#[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
pub mod unix;
#[cfg(any(
    target_os = "freebsd",
    target_os = "macos",
    target_os = "openbsd",
    windows
))]
mod view;
#[cfg(windows)]
pub mod windows;
pub mod wire;

pub use decoders::SandboxedDecoders;

use std::ffi::OsString;
use std::process::ExitCode;

/// The argument that makes a Photon executable run as a decoder child. The kind of media
/// follows it.
pub const DECODER_ARGUMENT: &str = "--media-decoder";

/// Run as a decoder child if `arguments` (without the program's name) ask for it.
///
/// Every executable that decodes must call this first in `main`, before it starts a thread or
/// opens anything. `None` means this is an ordinary start.
#[must_use]
pub fn run_as_decoder_child(arguments: impl IntoIterator<Item = OsString>) -> Option<ExitCode> {
    let mut arguments = arguments.into_iter();
    if arguments.next()? != DECODER_ARGUMENT {
        return None;
    }
    let kind = arguments
        .next()
        .and_then(|kind| wire::MediaKind::from_argument(kind.to_str()?));
    Some(run_child(kind, arguments))
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn run_child(kind: Option<wire::MediaKind>, _: impl Iterator<Item = OsString>) -> ExitCode {
    kind.map_or_else(|| ExitCode::from(2), linux::child::run)
}

#[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
fn run_child(kind: Option<wire::MediaKind>, _: impl Iterator<Item = OsString>) -> ExitCode {
    kind.map_or_else(|| ExitCode::from(2), unix::child::run)
}

#[cfg(windows)]
fn run_child(kind: Option<wire::MediaKind>, rest: impl Iterator<Item = OsString>) -> ExitCode {
    kind.map_or_else(|| ExitCode::from(2), |kind| windows::child::run(kind, rest))
}

/// No sandbox here yet, so no decoder child either.
#[cfg(not(any(
    target_os = "android",
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
)))]
fn run_child(_: Option<wire::MediaKind>, _: impl Iterator<Item = OsString>) -> ExitCode {
    ExitCode::from(2)
}
