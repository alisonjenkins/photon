//! The decoder child as a program of its own, for Windows (see `photon_decoder::windows`).

use std::process::ExitCode;

fn main() -> ExitCode {
    photon_decoder::run_as_decoder_child(std::env::args_os().skip(1))
        .unwrap_or_else(|| ExitCode::from(2))
}
