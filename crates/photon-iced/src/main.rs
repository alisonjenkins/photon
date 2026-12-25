//! Photon on iced over the real core: the user's account by default, or the in-memory back-end
//! or a test account when asked.

use std::process::ExitCode;
use std::sync::Arc;

use iced::{Subscription, Task};
use photon_api::PhotonCore;
use photon_api::session::{Session, SignedOut};
use photon_iced::alerts::Alerts;
use photon_iced::asked::{Ask, Asks};
use photon_iced::diagnostics::Diagnostics;
use photon_iced::launch::{Backend, Launch};
use photon_iced::shell::{Handoff, Message, Shell};
#[cfg(target_os = "linux")]
use photon_core::store_lock::StoreLockError;
#[cfg(target_os = "linux")]
use photon_native::running;
#[cfg(target_os = "linux")]
use photon_native::wire::WireError;

/// Where this run sends telemetry, set once at start.
static TELEMETRY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// What "Save diagnostics" writes: the lines the log keeps, set once at start.
static DIAGNOSTICS: std::sync::OnceLock<Diagnostics> = std::sync::OnceLock::new();

fn main() -> ExitCode {
    // First of all: started as the child that decodes a call's media, this is nothing else.
    #[cfg(target_os = "linux")]
    if let Some(ended) = photon_native::run_as_decoder_child() {
        return ended;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    if let Some(key) = photon_iced::launch::call_key(&args) {
        return match photon_native::outside_keys::send(key) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("photon-iced: {error}");
                ExitCode::FAILURE
            }
        };
    }
    // Before any thread starts: each new one may otherwise open a heap of its own.
    let few_arenas = photon_native::allocator::cap_arenas();
    // Kept for the whole run: dropping it flushes and stops the telemetry export.
    let logging = photon_iced::logging::start();
    // `main` runs once, so this is the only set.
    let _ = TELEMETRY.set(logging.endpoint().map(str::to_owned));
    let _ = DIAGNOSTICS.set(logging.diagnostics());
    let launch = match Launch::parse(args) {
        Ok(launch) => launch,
        Err(error) => {
            eprintln!("photon-iced: {error}");
            return ExitCode::from(2);
        }
    };
    tracing::info!(backend = ?launch.backend, exit_after = ?launch.exit_after, few_arenas, "starting photon-iced");
    match launch.backend {
        Backend::Real => real(&launch),
        Backend::InMemory => in_memory(&launch),
        Backend::TestAccount => test_account(&launch),
    }
}

#[cfg(feature = "fake")]
fn in_memory(launch: &Launch) -> ExitCode {
    use photon_client::fake::FakeClient;
    use photon_core::{Core, FakePort};

    let (core, signed_out) = Core::new(FakePort::new(FakeClient::new()));
    use_downloads(&core);
    run(
        launch,
        Arc::new(core),
        signed_out,
        Alerts::default(),
        Asks::default(),
        |core, session| (Shell::new(core, session), Task::none()),
    )
}

/// The user's account: the saved session restored from the keyring, or the sign-in screen.
#[cfg(target_os = "linux")]
fn real(launch: &Launch) -> ExitCode {
    // Runs calls and the network watch; it outlives the window.
    let executor = match photon_core::runtime::Executor::new() {
        Ok(executor) => executor,
        Err(error) => {
            eprintln!("photon-iced: the async runtime did not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    match photon_iced::platform::open(&executor) {
        Ok(account) => {
            tracing::info!(?account, "opened the real account");
            let photon_iced::platform::RealAccount {
                core,
                signed_out,
                alerts,
                ..
            } = account;
            let asks = Asks::default();
            hear_other_starts(&asks);
            let last = Arc::clone(&core);
            let code = run(launch, core, signed_out, alerts, asks, Shell::restoring);
            last.let_other_apps_be();
            if let Some(leaving) = last.stop_playing() {
                executor.finish(leaving);
            }
            code
        }
        Err(WireError::Store(StoreLockError::AlreadyRunning { path }))
            if running::hand_over(&path, &asked_by(launch)) =>
        {
            println!("Photon is already running. It was asked to come to the front.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("photon-iced: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What this start asks of a Photon that already runs.
#[cfg(target_os = "linux")]
fn asked_by(launch: &Launch) -> Ask {
    launch.link.clone().map_or(Ask::Show, Ask::Open)
}

/// Do what later starts of Photon ask, while this one runs.
#[cfg(target_os = "linux")]
fn hear_other_starts(asks: &Asks) {
    let Some(store) = photon_core::paths::default_store_location() else {
        return;
    };
    let asks = asks.clone();
    let lock = photon_core::store_lock::lock_path_for(&store);
    running::listen(&lock, move |ask| asks.ask(ask));
}

#[cfg(not(target_os = "linux"))]
fn real(_: &Launch) -> ExitCode {
    eprintln!(
        "photon-iced: this platform has no native back-end yet; pass --fake for the in-memory one"
    );
    ExitCode::from(2)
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
            run(
                launch,
                Arc::new(core),
                signed_out,
                Alerts::default(),
                Asks::default(),
                Shell::restoring,
            )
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

/// Save files to the desktop's Downloads folder, open them with its default app, and play
/// videos and voice messages.
#[cfg_attr(
    not(any(feature = "fake", feature = "test-account")),
    allow(dead_code, reason = "a build with no back-end saves nothing")
)]
fn use_downloads<P>(core: &photon_core::Core<P>) {
    core.use_downloads(
        photon_native::files::downloads_dir(),
        Arc::new(photon_native::files::open_with_desktop),
    );
    core.use_file_shower(Arc::new(photon_native::files::show_in_folder));
    // Videos and voice messages play only where their decoder can be confined; elsewhere they are files.
    #[cfg(target_os = "linux")]
    {
        let voice = photon_native::voice_player::SandboxedVoicePlayer::default();
        let videos = photon_native::video_player::SandboxedVideoPlayer::beside(&voice);
        core.use_video_player(Arc::new(videos));
        core.use_video_reader(Arc::new(photon_native::video_reader::SandboxedVideoReader));
        core.use_voice_player(Arc::new(voice));
    }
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

/// Open the window over `core`; `first` builds the first shell from the signed-out session,
/// and it shows notices and plays sounds through `alerts`, and does what `asks` gets.
#[cfg_attr(
    not(any(feature = "fake", feature = "test-account", target_os = "linux")),
    allow(dead_code, reason = "a build with no back-end never opens the window")
)]
fn run<C>(
    launch: &Launch,
    core: Arc<C>,
    signed_out: Session<SignedOut>,
    alerts: Alerts,
    asks: Asks,
    first: FirstShell<C>,
) -> ExitCode
where
    C: PhotonCore + 'static,
{
    // The telemetry settings page says where this run sends telemetry, or how to send it.
    core.show_telemetry(TELEMETRY.get().and_then(Option::as_deref));
    // iced boots the app once; the session goes to that first shell.
    let signed_out = Handoff::new(signed_out);
    let alerts = Handoff::new(alerts);
    // The desktop says when the person goes idle; the first shell tells the core.
    let idle = Handoff::new(
        photon_native::idle::os_idle_watch().and_then(|watch| photon_native::idle::follow(&*watch)),
    );
    let exit_after = launch.exit_after;
    if let Some(link) = &launch.link {
        asks.ask(Ask::Open(link.clone()));
    }
    let result = iced::daemon(
        move || {
            let (shell, task) = signed_out.take().map_or_else(
                || (Shell::without_session(Arc::clone(&core)), Task::none()),
                |session| first(Arc::clone(&core), session),
            );
            let mut shell = with_saved_panels(shell)
                .with_asks(asks.clone())
                .with_diagnostics(DIAGNOSTICS.get().cloned().unwrap_or_default());
            if let Some(idle) = idle.take().flatten() {
                shell = shell.with_idle(move || idle.take());
            }
            // A daemon opens no window of its own.
            let open = shell.open_main();
            let task = Task::batch([task, open]);
            match alerts.take() {
                Some(alerts) => (shell.with_alerts(alerts), task),
                None => (shell, task),
            }
        },
        Shell::update,
        Shell::view_of,
    )
    .title(Shell::title)
    .scale_factor(|shell, _| shell.scale_factor())
    .theme(|shell: &Shell<_>, _| shell.theme())
    .style(|_, theme| photon_iced::look::window(theme))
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
