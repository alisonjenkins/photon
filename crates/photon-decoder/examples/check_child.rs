//! Checks that a packed Photon starts as the confined decoder child, sound and video: the libraries
//! that came with it must load, and every layer of the sandbox must be in force.
//!
//! `cargo run -p photon-decoder --example check_child -- <photon-iced>`

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use photon_decoder::DECODER_ARGUMENT;
    use photon_decoder::link::DecoderSandbox as _;
    use photon_decoder::linux::LinuxSandbox;
    use photon_decoder::wire::{Layers, MediaKind};

    let Some(program) = std::env::args_os().nth(1) else {
        eprintln!("usage: check_child <photon-iced>");
        return ExitCode::from(2);
    };
    let sandbox = LinuxSandbox::with_program(program, [DECODER_ARGUMENT]);
    let every = Layers::SYSCALLS
        .with(Layers::FILES)
        .with(Layers::NETWORK)
        .with(Layers::LIMITS);
    for kind in [MediaKind::Audio, MediaKind::Video] {
        match sandbox.spawn(kind) {
            Ok(started) if started.layers.has(every) => println!("{kind:?}: confined"),
            Ok(started) => {
                eprintln!("{kind:?}: only confined by {:?}", started.layers);
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("{kind:?}: no confined child: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("only Photon for Linux is its own decoder child");
    ExitCode::from(2)
}
