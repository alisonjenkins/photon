//! Photon on iced in the browser (spec 017, T075): the browser's wiring point.
//!
//! [`photon_web::wire`] builds the client on the page's thread, its `IndexedDB` store sealed
//! under a passphrase, and the vault the passphrase gate opens it through. The core gets the
//! gate, so the shell asks for the passphrase before it restores the saved session. Sign-in
//! by password or SSO (a pop-up, `sso-callback.html`) works as on the desktop.
//!
//! Not wired yet: calls (iced has no call wiring on any target so far) and settings kept between
//! visits (the core's settings are in memory here). `just web-build-iced` builds this into
//! `target/web-iced/`.

#[cfg(target_arch = "wasm32")]
#[path = "web/fonts.rs"]
mod fonts;

#[cfg(target_arch = "wasm32")]
fn main() {
    use std::sync::Arc;

    use photon_core::Core;
    use photon_iced::shell::{Handoff, Shell};

    // The E2EE worker loads this same module; it only wants the transform exports.
    if photon_browser::e2ee_worker::in_worker() {
        return;
    }
    let filter = "info,wgpu=warn,naga=warn";
    let _tracing = photon_browser::tracing_layer::init(filter, 2_000)
        .map_err(|error| web_log(&format!("photon-iced: logging is off: {error}")));

    // Settings are not kept here yet, so the page speaks the browser's language.
    let locale = web_sys::window().and_then(|window| window.navigator().language());
    let language = locale.as_deref().and_then(photon_text::Language::of_locale);
    photon_text::speak(language.unwrap_or_default());

    let wired = match photon_web::wire::wire(photon_web::wire::Options::default()) {
        Ok(wired) => wired,
        Err(error) => {
            tracing::error!(%error, "cannot start");
            web_log(&format!("photon-iced: cannot start: {error}"));
            return;
        }
    };
    let (core, signed_out) = Core::new(Arc::new(wired.port));
    let core = Arc::new(match wired.vault {
        Some(vault) => core.with_vault(vault),
        None => core,
    });
    tracing::info!("starting Photon (iced) in the browser");

    let signed_out = Handoff::new(signed_out);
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
            let coloured = iced::system::theme().map(photon_iced::shell::Message::SystemTheme);
            let fonts = fonts::load().discard();
            (shell, iced::Task::batch([started, coloured, fonts]))
        },
        Shell::update,
        Shell::view,
    )
    .title("Photon")
    .scale_factor(Shell::scale_factor)
    .theme(Shell::theme)
    .style(|_, theme| photon_iced::look::window(theme))
    .subscription(Shell::subscription)
    .run();
    if let Err(error) = result {
        tracing::error!(%error, "the page's window failed");
    }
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
