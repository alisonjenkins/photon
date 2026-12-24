//! This binary starts again as the confined child that decodes a call's media (spec 010).
//!
//! The whole binary, not the decoder crate's own probe: everything it links runs its start-up
//! code in the child too, and `main` must hand over before it does anything else.
#![cfg(target_os = "linux")]
#![allow(clippy::panic)]

use photon_decoder::link::DecoderSandbox as _;
use photon_decoder::linux::LinuxSandbox;
use photon_decoder::wire::{Layers, MediaKind};

#[test]
fn it_runs_as_a_confined_decoder() {
    let sandbox = LinuxSandbox::with_program(
        env!("CARGO_BIN_EXE_photon-headless"),
        [photon_decoder::DECODER_ARGUMENT],
    );
    for kind in [MediaKind::Audio, MediaKind::Video] {
        let started = sandbox
            .spawn(kind)
            .unwrap_or_else(|error| panic!("no {kind:?} child: {error}"));
        assert!(started.layers.has(Layers::SYSCALLS.with(Layers::LIMITS)));
    }
}
