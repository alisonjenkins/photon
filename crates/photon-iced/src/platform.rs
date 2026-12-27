//! The core over the user's real account, wired the way every native front end wires it
//! (spec 017, T029).
//!
//! [`photon_native::wire`] makes the real client over the system keyring and the default
//! store, with the notifier, sound player, network watch and call builder around it. This
//! module hands those to the iced side: the notifier and sound player go into the shell's
//! [`Alerts`] (whose click handler the notifier was made with), the call builder runs each call
//! on the executor, and the network watch restarts sync and reconnects the call after the
//! host's network changes. Sharing from OBS (row 70) keeps its stream key in the same secret
//! store as the session, and each call opens the WHIP endpoint the OBS page describes. Nothing
//! here opens the sound output or the notification service: each starts on first use. The
//! OBS page reads its stream key at once, so the call bar can show where OBS should stream.

use std::path::PathBuf;
use std::sync::Arc;

use photon_platform::BoxAny;
use photon_platform::SecretStore;
use photon_platform::loudness::EvenLoudness;
use photon_platform::voice_places::VoicePlaces;
use photon_api::session::{Session, SignedOut};
use photon_core::Core;
use photon_core::call::presence_feed::ClientPresence;
use photon_core::client_port::RealPort;
use photon_core::proxy::ProxySettings;
use photon_core::runtime::Executor;
use photon_core::session_meta::SessionMetaFile;
use photon_core::settings::FsStorage;
use photon_core::settings::SettingsService;
use photon_core::settings::sections::language::speak_as_chosen;
use photon_native::obs::Obs;
use photon_core::background::BackgroundFiles;
use photon_native::background::NativeBackgroundFiles;
use photon_native::own_sounds::NativeSoundFiles;
use photon_native::wire::{Options, WireError, Wired};

use crate::alerts::Alerts;

/// The core over the real client.
pub type RealCore = Core<RealPort>;

/// The real account, ready for the first shell.
pub struct RealAccount {
    pub core: Arc<RealCore>,
    /// The session the first shell restores.
    pub signed_out: Session<SignedOut>,
    /// The desktop's notifier and sound player, for [`Shell::with_alerts`].
    ///
    /// [`Shell::with_alerts`]: crate::shell::Shell::with_alerts
    pub alerts: Alerts,
    /// Keeps the network watch running; `None` where the platform refused it.
    network: Option<BoxAny>,
}

impl std::fmt::Debug for RealAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealAccount")
            .field("alerts", &self.alerts)
            .field("network", &self.network.is_some())
            .finish_non_exhaustive()
    }
}

impl RealAccount {
    /// Whether the host's network is watched, so a change reconnects at once.
    #[must_use]
    pub const fn follows_network(&self) -> bool {
        self.network.is_some()
    }
}

/// The real account over the system keyring and the default store; calls and the network
/// watch run on `executor`.
///
/// # Errors
/// [`WireError`] when the platform has no data directory or another Photon has the store.
#[tracing::instrument(name = "iced.real_account", skip_all)]
pub fn open(executor: &Executor) -> Result<RealAccount, WireError> {
    let alerts = Alerts::default();
    let wired = photon_native::wire::wire(options(&alerts, None))?;
    let obs_secrets = Some(Arc::clone(&wired.secrets));
    let kept = photon_core::paths::default_settings_dir();
    Ok(assemble(wired, alerts, executor, obs_secrets, kept))
}

/// [`open`] over a private store and session file, keeping settings in `kept`, with the encrypted secrets file under
/// `passphrase` instead of the keyring, so a test touches nothing of the user's.
///
/// The OBS page keeps its stream key in `obs_secrets`; with none it never reads or makes one,
/// and a share from OBS asks for setup.
///
/// # Errors
/// [`WireError::Store`] when another Photon has the store.
pub fn open_at(
    passphrase: String,
    store: PathBuf,
    session_file: Option<SessionMetaFile>,
    kept: Option<PathBuf>,
    obs_secrets: Option<Arc<dyn SecretStore>>,
    executor: &Executor,
) -> Result<RealAccount, WireError> {
    let alerts = Alerts::default();
    let wired = photon_native::wire::wire_at(
        options(&alerts, Some(passphrase)),
        store,
        session_file,
        kept.clone(),
    )?;
    Ok(assemble(wired, alerts, executor, obs_secrets, kept))
}

fn options(alerts: &Alerts, secret_passphrase: Option<String>) -> Options {
    Options {
        secret_passphrase,
        // A click opens the room on the shell's next wake.
        on_notification_click: alerts.on_click(),
    }
}

/// Offers what only some desktops have.
fn use_what_the_desktop_has(core: &RealCore) {
    if let Some(login) = photon_native::start_at_login::Autostart::new() {
        core.use_start_at_login(Arc::new(login));
    }
    if let Some(links) = photon_native::matrix_links::LinkApps::new() {
        core.use_matrix_links(Arc::new(links));
    }
    if let Some(overlay) = photon_native::overlay::LayerOverlay::new(crate::call_list::painter) {
        core.use_overlay(Arc::new(overlay));
    }
}

/// Recordings and clips go to Downloads, and speech is written down and
/// messages are translated on this computer.
fn use_recordings(core: &RealCore) {
    core.use_recorder(Arc::new(photon_native::recorder::FileRecorder::new(
        photon_native::files::downloads_dir(),
    )));
    if let Some(folder) = photon_native::files::downloads_dir() {
        core.offer_clips(folder);
    }
    if let Some(captioner) = photon_native::captions::SpeechCaptioner::for_user() {
        let writer = Arc::new(captioner.writer());
        core.use_speech_model(Arc::new(captioner), Some(writer));
    }
    if let Some(translator) = photon_native::translator::ModelTranslator::for_user() {
        core.use_translator(Arc::new(translator));
    }
}

fn assemble(
    wired: Wired,
    alerts: Alerts,
    executor: &Executor,
    obs_secrets: Option<Arc<dyn SecretStore>>,
    kept: Option<PathBuf>,
) -> RealAccount {
    let Wired {
        port,
        secrets,
        sounds,
        notifier,
        network,
        calls,
    } = wired;
    let sound_files = NativeSoundFiles::new(sounds.clone());
    let alerts = alerts.with_back_ends(Some(notifier), Some(sounds));
    let presence = ClientPresence::new(Arc::new(port.clone()));
    // The settings and recent emoji hold between starts, in the files Photon always kept.
    let recent_emoji = kept.as_ref().map(|dir| dir.join("recent_emoji.json"));
    // The page writes the choice where the port reads it.
    let proxy = ProxySettings::kept_in(Arc::new(FsStorage), kept.clone());
    let settings = SettingsService::new(Arc::new(FsStorage), kept, photon_core::request_ui_wake);
    let locale = photon_native::dictionaries::desktop_language();
    // Before the core is made, which writes the names of the keys as it starts.
    speak_as_chosen(&settings, locale.as_deref());
    let (core, signed_out) = Core::new(port);
    let core = core.with_settings(settings);
    let core = match recent_emoji {
        Some(file) => core.with_recent_emoji_file(file),
        None => core,
    };
    crate::assembly::use_files_and_clips(&core);
    let background_files: Arc<dyn BackgroundFiles> = Arc::new(NativeBackgroundFiles);
    core.use_background_files(&background_files);
    core.use_sound_files(Arc::new(sound_files));
    core.use_settings_files(Arc::new(photon_native::settings_files::DesktopSettingsFiles));
    let core = Arc::new(core);
    core.network_page()
        .start(proxy, Arc::clone(&secrets), executor.spawner());
    // The OBS page reads or makes its stream key now; a call opens what the page chose.
    let obs = Obs::new(Arc::clone(core.obs()), obs_secrets);
    obs.start(Some(executor.spawner()));
    core.speakers()
        .use_output(Arc::new(photon_native::speakers::NativeSpeakers));
    core.use_lock_store(secrets);
    if let Some(watch) = photon_native::idle::os_idle_watch() {
        core.use_idle_watch(Arc::from(watch));
    }
    core.offer_all_sound_echo();
    use_recordings(&core);
    if let Some(apps) = photon_native::other_apps::os_other_apps() {
        core.use_other_apps(apps);
    }
    core.use_stay_awake(Arc::new(photon_native::awake::DesktopAwake::default()));
    core.use_speech(Arc::new(photon_native::speech::SpeechDispatcher::default()));
    // Mute and deafen from a key the desktop binds, while another window has the keyboard.
    let keyed_core = Arc::clone(&core);
    executor.spawn(photon_native::outside_keys::serve(Arc::new(move |key| {
        keyed_core.calls().press(key)
    })));
    core.use_do_not_disturb(Arc::new(photon_native::do_not_disturb::DesktopDoNotDisturb));
    let even_loudness = EvenLoudness::default();
    core.use_even_loudness(even_loudness.clone());
    let voice_places = VoicePlaces::default();
    core.use_voice_places(voice_places.clone());
    let calls = calls
        .with_stream_provider(obs.provider())
        .with_even_loudness(even_loudness)
        .with_voice_places(voice_places);
    let spawner = executor.spawner();
    core.calls()
        .wire(Arc::new(calls), Arc::new(move |task| spawner.spawn(task)));
    core.device_checks()
        .use_devices(photon_native::device_check::devices(core.calls()));
    if let Some(screen) = photon_native::screen::for_recording(core.calls().video_quality()) {
        core.use_screen_recording(screen);
    }
    core.offer_text_shortcuts();
    core.use_dictionaries(Arc::new(photon_native::dictionaries::Hunspell::new()));
    use_desktop(&core, executor);
    // Who is in the open room's call, for its join button.
    core.calls().watch_presence(Arc::new(presence));
    let settled_core = Arc::clone(&core);
    let network = photon_native::network::follow(
        &*network,
        Arc::new(move || settled_core.network_settled()),
    )
    .map(|following| {
        executor.spawn(following.task);
        following.guard
    });
    tracing::info!(
        network = network.is_some(),
        "the real account is wired; restoring its saved session"
    );
    RealAccount {
        core,
        signed_out,
        alerts,
        network,
    }
}

/// Offer what only a desktop has: what some of them lack, games, the tray and music.
fn use_desktop(core: &RealCore, executor: &Executor) {
    use_what_the_desktop_has(core);
    core.use_direct_links(Arc::new(photon_native::direct::DirectConnections::default()));
    if let Some(games) = photon_native::games::SteamGames::new() {
        let spawner = executor.spawner();
        core.use_games(Arc::new(games), Arc::new(move |task| spawner.spawn(task)));
    }
    core.use_tray(Arc::new(photon_native::tray::DesktopTray::default()));
    let spawner = executor.spawner();
    core.use_music(
        Arc::new(photon_native::music::DesktopMusic::new()),
        Arc::new(move |task| spawner.spawn(task)),
    );
}
