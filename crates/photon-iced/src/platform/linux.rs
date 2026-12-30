//! What the core is offered from a Linux desktop only, over D-Bus, Wayland and the XDG folders.

use std::sync::Arc;

use photon_native::stream_share::SpawnPump;

use super::RealCore;

/// Offers `core` everything this desktop has. `spawn` runs what has to keep going.
pub fn use_desktop(core: &Arc<RealCore>, spawn: &SpawnPump) {
    use_what_the_desktop_has(core);
    core.use_settings_files(Arc::new(
        photon_native::settings_files::DesktopSettingsFiles,
    ));
    core.offer_all_sound_echo();
    core.use_stay_awake(Arc::new(photon_native::awake::DesktopAwake::default()));
    core.use_speech(Arc::new(photon_native::speech::SpeechDispatcher::default()));
    // Mute and deafen from a key the desktop binds, while another window has the keyboard.
    let keyed_core = Arc::clone(core);
    spawn(Box::pin(photon_native::outside_keys::serve(Arc::new(
        move |key| keyed_core.calls().press(key),
    ))));
    core.use_do_not_disturb(Arc::new(photon_native::do_not_disturb::DesktopDoNotDisturb));
    if let Some(games) = photon_native::games::SteamGames::new() {
        core.use_games(Arc::new(games), Arc::clone(spawn));
    }
    core.use_tray(Arc::new(photon_native::tray::DesktopTray::default()));
    core.use_music(
        Arc::new(photon_native::music::DesktopMusic::new()),
        Arc::clone(spawn),
    );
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
