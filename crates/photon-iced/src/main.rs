//! The iced spike over the real core, on the in-memory back-end or a test account.

use std::process::ExitCode;
use std::sync::Arc;

use iced::{Subscription, Task};
use photon_api::PhotonCore;
use photon_api::session::{Session, SignedOut};
use photon_iced::launch::{Backend, Launch};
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
    tracing::info!(backend = ?launch.backend, exit_after = ?launch.exit_after, "starting the iced spike");
    match launch.backend {
        Backend::InMemory => in_memory(&launch),
        Backend::TestAccount => test_account(&launch),
    }
}

#[cfg(feature = "fake")]
fn in_memory(launch: &Launch) -> ExitCode {
    use elementium_client::fake::FakeClient;
    use photon_core::{Core, FakePort};

    let (core, signed_out) = Core::new(FakePort::new(FakeClient::new()));
    use_downloads(&core);
    run(launch, Arc::new(core), signed_out, |core, session| {
        (Shell::new(core, session), Task::none())
    })
}

#[cfg(not(feature = "fake"))]
fn in_memory(_: &Launch) -> ExitCode {
    eprintln!("photon-iced: this build has no in-memory back-end; build with --features fake");
    ExitCode::from(2)
}

#[cfg(feature = "test-account")]
fn test_account(launch: &Launch) -> ExitCode {
    match photon_iced::test_account::core() {
        Ok((core, signed_out)) => {
            use_downloads(&core);
            run(launch, Arc::new(core), signed_out, Shell::restoring)
        }
        Err(error) => {
            eprintln!("photon-iced: {error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(not(feature = "test-account"))]
fn test_account(_: &Launch) -> ExitCode {
    eprintln!(
        "photon-iced: this build has no test-account back-end; build with --features test-account"
    );
    ExitCode::from(2)
}

/// Save files to the desktop's Downloads folder, and open them with its default app.
#[cfg_attr(
    not(any(feature = "fake", feature = "test-account")),
    allow(dead_code, reason = "a build with no back-end saves nothing")
)]
fn use_downloads<P>(core: &photon_core::Core<P>) {
    core.use_downloads(
        photon_native::files::downloads_dir(),
        Arc::new(photon_native::files::open_with_desktop),
    );
}

/// Builds the first shell, and the task it starts with, from the signed-out session.
type FirstShell<C> = fn(Arc<C>, Session<SignedOut>) -> (Shell<C>, Task<Message>);

/// `shell` with the panel sizes the last run saved, and saving them as they change.
fn with_saved_panels<C: PhotonCore>(shell: Shell<C>) -> Shell<C> {
    use photon_core::runtime::{read_session_meta, write_session_meta};
    use photon_iced::panels::{PanelPrefs, PrefsSaver};

    let Some(path) = photon_core::paths::default_session_meta_path()
        .map(|path| path.with_file_name("panels-iced.json"))
    else {
        return shell;
    };
    let prefs = match read_session_meta(&path) {
        Ok(Some(bytes)) => PanelPrefs::parse(&bytes),
        Ok(None) => PanelPrefs::default(),
        Err(error) => {
            tracing::warn!(%error, "could not read the panel sizes");
            PanelPrefs::default()
        }
    };
    shell.with_panel_prefs(
        prefs,
        PrefsSaver::new(move |prefs| {
            if let Err(error) = write_session_meta(&path, &prefs.to_bytes()) {
                tracing::warn!(%error, "could not save the panel sizes");
            }
        }),
    )
}

/// Open the window over `core`; `first` builds the first shell from the signed-out session.
#[cfg_attr(
    not(any(feature = "fake", feature = "test-account")),
    allow(dead_code, reason = "a build with no back-end never opens the window")
)]
fn run<C>(
    launch: &Launch,
    core: Arc<C>,
    signed_out: Session<SignedOut>,
    first: FirstShell<C>,
) -> ExitCode
where
    C: PhotonCore + 'static,
{
    // iced boots the app once; the session goes to that first shell.
    let signed_out = Handoff::new(signed_out);
    let exit_after = launch.exit_after;
    let result = iced::application(
        move || {
            let (shell, task) = signed_out.take().map_or_else(
                || (Shell::without_session(Arc::clone(&core)), Task::none()),
                |session| first(Arc::clone(&core), session),
            );
            (with_saved_panels(shell), task)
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
