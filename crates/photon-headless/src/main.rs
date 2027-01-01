//! `photon-headless`: the client with no window and no renderer (spec 016, R18).
//!
//! It restores the saved session, syncs, optionally joins a room's call with `--join`, then
//! idles, driving `photon-core` directly. It exists so the RAM and CPU of the client's logic
//! can be measured apart from any renderer, so it links none (`check-crate-boundaries.sh`).

mod cli;
#[cfg(feature = "fake")]
mod fake;
mod launch;
#[cfg(any(target_os = "linux", windows))]
mod real;
mod run;
mod watched_shares;

use std::process::ExitCode;

use tracing_subscriber::EnvFilter;

fn main() -> ExitCode {
    // First of all: started as the child that decodes a call's media, this is nothing else.
    #[cfg(target_os = "linux")]
    if let Some(ended) = photon_native::run_as_decoder_child() {
        return ended;
    }
    let options = match cli::parse_args(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("photon-headless: {error}\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,turn_client_proto=warn")),
        )
        .with_writer(std::io::stderr)
        .init();
    match launch::launch(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let mut message = error.to_string();
            let mut cause = std::error::Error::source(&error);
            while let Some(source) = cause {
                message = format!("{message}: {source}");
                cause = source.source();
            }
            eprintln!("photon-headless: {message}");
            ExitCode::FAILURE
        }
    }
}
