//! Telling the core which video tiles can be seen, so that a camera nobody sees is paused.

use iced::time::Instant;
use photon_api::PhotonCore;

use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Tell the core how the video tiles stand on screen, when that changed. Needs no timer:
    /// while pictures come they wake the shell, and a paused tile wakes it once drawn again.
    pub(super) fn show_tile_sights(&self) {
        let sights = self.gui.call.video().sights().changed(Instant::now());
        if let Some(sights) = sights {
            tracing::debug!(tiles = sights.len(), "video tiles changed on screen");
            self.core.show_tile_sights(&sights);
        }
    }

    /// Tell the core where across the call each person is, for who wants to hear them there.
    pub(super) fn show_voice_places(&self) {
        if self.joined.is_some() {
            self.core.place_voices(&self.gui.call.places());
        }
    }
}
