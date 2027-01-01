//! `photon-weak-network`: a call between two Photon clients, one of them on a simulated weak
//! network, and how well they heard and saw each other.
//!
//! Run it with `just test-weak-network`; see `README.md` beside this crate.
//!
//! Each call runs in a process and a network namespace of its own, so several run at once, and
//! nothing of this computer's network, sound or cameras is touched. Needs Linux, `ip`, `unshare`
//! and a `LiveKit` server.
#![cfg_attr(
    target_os = "linux",
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        clippy::indexing_slicing,
        clippy::print_stdout,
        clippy::suboptimal_flops,
        clippy::unchecked_time_subtraction,
        reason = "a measuring tool that ships in nothing: it is full of sums, and a wrong one \
                  should end it"
    )
)]
#![cfg_attr(test, allow(clippy::expect_used, clippy::panic))]

#[cfg(target_os = "linux")]
mod client;
#[cfg(target_os = "linux")]
mod link;
#[cfg(target_os = "linux")]
mod many;
#[cfg(target_os = "linux")]
mod picture;
#[cfg(target_os = "linux")]
mod report;
#[cfg(target_os = "linux")]
mod run;
#[cfg(target_os = "linux")]
mod scenario;
#[cfg(target_os = "linux")]
mod sfu;
#[cfg(target_os = "linux")]
mod voice;
#[cfg(target_os = "linux")]
mod wire;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    // First of all: started as the child that decodes a call's media, this is nothing else.
    if let Some(ended) = photon_native::run_as_decoder_child() {
        return ended;
    }
    let options = match scenario::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(problem) => {
            eprintln!("{problem}");
            return ExitCode::from(2);
        }
    };
    if options.list {
        for scenario in &options.scenarios {
            println!("{:12} {}", scenario.name, scenario.about);
        }
        return ExitCode::SUCCESS;
    }
    let done = if options.inside {
        many::inside(&options)
    } else {
        many::outside(&options)
    };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("photon-weak-network: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("photon-weak-network runs on Linux only");
    ExitCode::FAILURE
}
