//! The iced spike over the real core on its in-memory back-end.

use std::process::ExitCode;
use std::sync::Arc;

use elementium_client::fake::FakeClient;
use iced::Subscription;
use photon_core::{Core, FakePort};
use photon_iced::launch::Launch;
use photon_iced::shell::{Handoff, Message, Shell};

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let launch = match Launch::parse(std::env::args().skip(1)) {
        Ok(launch) => launch,
        Err(error) => {
            eprintln!("photon-iced: {error}");
            return ExitCode::from(2);
        }
    };
    tracing::info!(exit_after = ?launch.exit_after, "starting the iced spike on the in-memory back-end");

    let (core, signed_out) = Core::new(FakePort::new(FakeClient::new()));
    let core = Arc::new(core);
    // iced boots the app once; the session goes to that first shell.
    let signed_out = Handoff::new(signed_out);
    let exit_after = launch.exit_after;
    let result = iced::application(
        move || {
            signed_out.take().map_or_else(
                || Shell::without_session(Arc::clone(&core)),
                |session| Shell::new(Arc::clone(&core), session),
            )
        },
        Shell::update,
        Shell::view,
    )
    .title("Photon (iced spike)")
    .subscription(move |shell| {
        let wakes = shell.subscription();
        match exit_after {
            Some(after) => {
                Subscription::batch([wakes, iced::time::every(after).map(|_| Message::Quit)])
            }
            None => wakes,
        }
    })
    .run();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("photon-iced: the window failed: {error}");
            ExitCode::FAILURE
        }
    }
}
