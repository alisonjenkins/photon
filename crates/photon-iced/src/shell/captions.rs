//! Turning the call's captions on and off from the call bar.

use photon_api::PhotonCore;

use super::Held;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn show_captions_of_call(&mut self, on: bool) {
        self.gui.call_area().close_bar_menu();
        if let (Held::SignedIn(session), Some(call)) = (&self.session, &self.joined) {
            self.core.show_captions(session, call, on);
        } else {
            tracing::debug!(on, "captions ignored: no call is up");
        }
        self.refresh();
    }
}
