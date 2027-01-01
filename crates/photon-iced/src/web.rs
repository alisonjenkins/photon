//! Photon on iced in the browser (spec 017, T075): the browser's wiring point.
//!
//! [`photon_web::wire`] builds the client on the page's thread, its `IndexedDB` store sealed
//! under a passphrase, and the vault the passphrase gate opens it through. The core gets the
//! gate, so the shell asks for the passphrase before it restores the saved session. Sign-in
//! by password or SSO (a pop-up, `sso-callback.html`) works as on the desktop.
//!
//! The settings, the recent emoji and the panel sizes hold between visits, in the browser's
//! `localStorage`.
//!
//! Calls run on the page's own thread, over the browser's microphone, camera and WebRTC.
//!
//! `just web-build-iced` builds this into `target/web-iced/`.

#[cfg(target_arch = "wasm32")]
#[path = "web/drops.rs"]
mod drops;
#[cfg(target_arch = "wasm32")]
#[path = "web/fonts.rs"]
mod fonts;

#[cfg(target_arch = "wasm32")]
fn main() {
    use std::sync::Arc;

    use photon_core::Core;
    use photon_core::call::presence_feed::ClientPresence;
    use photon_core::settings::PlatformStorage;
    use photon_core::settings::SettingsService;
    use photon_core::settings::sections::language::speak_as_chosen;
    use photon_iced::assembly::with_saved_panels;
    use photon_iced::diagnostics::Diagnostics;
    use photon_iced::shell::{Handoff, Shell};

    // The E2EE worker loads this same module; it only wants the transform exports.
    if photon_browser::e2ee_worker::in_worker() {
        return;
    }
    // Without this the console says "unreachable executed" and no more.
    std::panic::set_hook(Box::new(|why| web_log(&format!("photon-iced: {why}"))));
    let filter = "info,wgpu=warn,naga=warn";
    let kept = photon_browser::tracing_layer::init(filter, 2_000)
        .map_err(|error| web_log(&format!("photon-iced: logging is off: {error}")))
        .map(|log| log.diagnostics().clone());
    let diagnostics = kept.map_or_else(
        |()| Diagnostics::default(),
        |log| {
            Diagnostics::handed_over(move || {
                photon_browser::download::save_diagnostics(&log.lines())
                    .map_err(|error| error.to_string())
            })
        },
    );

    take_text();
    let settings = SettingsService::new(
        Arc::new(PlatformStorage),
        photon_core::paths::default_settings_dir(),
        photon_core::request_ui_wake,
    )
    .without(photon_core::settings::IN_A_BROWSER);
    // Before the core is made, which writes the names of the keys as it starts.
    let locale = web_sys::window().and_then(|window| window.navigator().language());
    speak_as_chosen(&settings, locale.as_deref());

    let wired = match photon_web::wire::wire(photon_web::wire::Options::default()) {
        Ok(wired) => wired,
        Err(error) => {
            tracing::error!(%error, "cannot start");
            web_log(&format!("photon-iced: cannot start: {error}"));
            return;
        }
    };
    let port = Arc::new(wired.port);
    let presence = ClientPresence::new(port.clone());
    let (core, signed_out) = Core::new(port);
    let core = core.with_settings(settings);
    core.offer_text_shortcuts();
    let core = match photon_core::paths::default_recent_emoji_path() {
        Some(file) => core.with_recent_emoji_file(file),
        None => core,
    };
    let core = Arc::new(match wired.vault {
        Some(vault) => core.with_vault(vault),
        None => core,
    });
    core.calls().wire(
        Arc::new(wired.calls),
        Arc::new(wasm_bindgen_futures::spawn_local),
    );
    // Who is in the open room's call, for its join button.
    core.calls().watch_presence(Arc::new(presence));
    tracing::info!("starting Photon (iced) in the browser");

    fit_the_page(&core);
    let asked = Arc::clone(&core);
    if let Err(error) = photon_browser::leaving::ask_while(move || in_call(&*asked)) {
        tracing::warn!(?error, "the page will close during a call without asking");
    }
    let signed_out = Handoff::new(signed_out);
    photon_iced::fonts::set_up(None);
    let result = iced::application(
        move || {
            let (shell, started) = signed_out.take().map_or_else(
                || {
                    (
                        Shell::without_session(Arc::clone(&core)),
                        iced::Task::none(),
                    )
                },
                |session| Shell::restoring(Arc::clone(&core), session),
            );
            let shell = shell.with_alerts(page_alerts(&core));
            let shell = with_saved_panels(shell).with_diagnostics(diagnostics.clone());
            (shell, iced::Task::batch([started, page_tasks()]))
        },
        update,
        Shell::page_view,
    )
    .title("Photon")
    .scale_factor(Shell::scale_factor)
    .theme(Shell::theme)
    .style(|_, theme| photon_iced::look::window(theme))
    .subscription(|shell| iced::Subscription::batch([shell.subscription(), drops::dropped()]))
    .run();
    if let Err(error) = result {
        tracing::error!(%error, "the page's window failed");
    }
}

/// Tells `core` what this browser can do: whether it shares screens, and how it saves a file.
#[cfg(target_arch = "wasm32")]
fn fit_the_page<P>(core: &photon_core::Core<P>) {
    if !photon_browser::screen::has_display_media() {
        core.calls().show_no_screens();
    }
    core.use_hand_over(std::sync::Arc::new(|name, bytes| {
        photon_browser::download::save_bytes(name, bytes)
            .map_err(|error| std::io::Error::other(error.to_string()))
    }));
}

/// Whether closing the page would end a call.
#[cfg(target_arch = "wasm32")]
fn in_call(core: &impl photon_api::PhotonCore) -> bool {
    use photon_api::calls::CallStatus;

    let status = core.call().snapshot().status.clone();
    matches!(
        status,
        CallStatus::Joining | CallStatus::Connected | CallStatus::Reconnecting { .. }
    )
}

/// Runs the shell, and keeps what is unread on the page's tab.
#[cfg(target_arch = "wasm32")]
fn update<P>(
    shell: &mut photon_iced::shell::Shell<photon_core::Core<P>>,
    message: photon_iced::shell::Message,
) -> iced::Task<photon_iced::shell::Message>
where
    photon_core::Core<P>: photon_api::PhotonCore,
{
    let next = shell.update(message);
    photon_browser::tab::name(&shell.core().window_title());
    next
}

/// What the app asks its page as it starts.
#[cfg(target_arch = "wasm32")]
fn page_tasks() -> iced::Task<photon_iced::shell::Message> {
    iced::Task::batch([
        iced::system::theme().map(photon_iced::shell::Message::SystemTheme),
        fonts::load().discard(),
        // The page hears no key until its canvas has the focus.
        iced::window::latest().and_then(iced::window::gain_focus),
        photon_iced::shell::find_main(),
    ])
}

/// Notices as the browser's notifications, with its leave for them told to `core`, and sounds
/// through its audio.
#[cfg(target_arch = "wasm32")]
fn page_alerts<P>(core: &photon_core::Core<P>) -> photon_iced::alerts::Alerts {
    use std::sync::Arc;

    use photon_iced::alerts::Alerts;
    use photon_iced::alerts::SoundPlayer;

    core.use_notice_leave(Arc::new(photon_web::alerts::PageLeave));
    let alerts = Alerts::default();
    let notifier = photon_web::alerts::PageNotifier::new(alerts.on_click());
    let sounds = SoundPlayer::new(Arc::new(photon_browser::sounds::PageSounds));
    alerts.with_back_ends(Some(Arc::new(notifier)), Some(sounds))
}

/// Has the page take text from the keyboard on a phone's screen, and from others that need more
/// than one key press for a letter.
#[cfg(target_arch = "wasm32")]
fn take_text() {
    if let Err(error) = photon_browser::typing::install() {
        tracing::error!(?error, "only single key presses can be typed");
    }
}

/// Say something in the browser's console, for when the log itself could not start.
#[cfg(target_arch = "wasm32")]
fn web_log(text: &str) {
    web_sys::console::error_1(&text.into());
}

/// Only the browser runs this bin.
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("photon-iced-web is the browser build: build it with `just web-build-iced`");
    std::process::exit(2);
}
