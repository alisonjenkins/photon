//! Checks that a packed Photon can start its confined decoder child, sound and video: the
//! libraries that came with it must load, and every layer of the sandbox must be in force.
//!
//! `cargo run -p photon-decoder --example check_child -- <program>`, where the program is
//! `photon-iced` itself on Linux and the `photon-decoder.exe` packed beside it on Windows.

use std::process::ExitCode;

#[cfg(any(target_os = "linux", windows))]
fn main() -> ExitCode {
    use photon_decoder::DECODER_ARGUMENT;
    use photon_decoder::link::DecoderSandbox as _;
    #[cfg(target_os = "linux")]
    use photon_decoder::linux::LinuxSandbox as Sandbox;
    #[cfg(windows)]
    use photon_decoder::windows::WindowsSandbox as Sandbox;
    use photon_decoder::wire::{Layers, MediaKind};

    let Some(program) = std::env::args_os().nth(1) else {
        eprintln!("usage: check_child <program>");
        return ExitCode::from(2);
    };
    let sandbox = Sandbox::with_program(program, [DECODER_ARGUMENT]);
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

#[cfg(not(any(target_os = "linux", windows)))]
fn main() -> ExitCode {
    eprintln!("Photon is not packed for this system yet");
    ExitCode::from(2)
}
