//! The confined child that decodes a call's media starts from what is shipped (spec 010).
//!
//! On Linux that is this binary, started again: everything it links runs its start-up code in
//! the child too, and `main` must hand over before it does anything else. On Windows it is the
//! `photon-decoder.exe` beside this binary, because the child may not use the window system and
//! a program that links it cannot start there.
#![cfg(any(target_os = "linux", windows))]
#![allow(clippy::panic)]

use photon_decoder::link::DecoderSandbox as _;
#[cfg(target_os = "linux")]
use photon_decoder::linux::LinuxSandbox as Sandbox;
#[cfg(windows)]
use photon_decoder::windows::WindowsSandbox as Sandbox;
use photon_decoder::wire::{Layers, MediaKind};

#[test]
fn the_shipped_decoder_starts_confined() {
    // Read when the test runs: the Windows tests run on another machine than they were built on.
    let app = std::env::var("CARGO_BIN_EXE_photon-iced")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_photon-iced").to_owned());
    let program = if cfg!(windows) {
        std::path::Path::new(&app).with_file_name("photon-decoder.exe")
    } else {
        app.into()
    };
    let sandbox = Sandbox::with_program(program, [photon_decoder::DECODER_ARGUMENT]);
    for kind in [MediaKind::Audio, MediaKind::Video] {
        let started = sandbox
            .spawn(kind)
            .unwrap_or_else(|error| panic!("no {kind:?} child: {error}"));
        assert!(started.layers.has(Layers::SYSCALLS.with(Layers::LIMITS)));
    }
}
