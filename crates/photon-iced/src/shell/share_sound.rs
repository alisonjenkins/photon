//! Sharing the sound of an application with no picture (spec 021 B45).

use photon_api::PhotonCore;

use super::Shell;
use crate::call_bar::BarMenu;

impl<C: PhotonCore> Shell<C> {
    /// Looks the sounds up as their menu opens, so it lists what plays now.
    pub(super) fn list_share_sounds(&self, menu: BarMenu) {
        if menu == BarMenu::ShareSound
            && let Some(call) = &self.joined
        {
            self.core.list_share_sounds(call);
        }
    }

    /// Shares the sound at `place` in the menu.
    pub(super) fn share_sound(&self, place: usize) {
        let sounds = self.core.call().snapshot().share_sounds.clone();
        let sound = sounds.as_deref().and_then(|sounds| sounds.get(place));
        let (Some(call), Some(sound)) = (&self.joined, sound) else {
            tracing::debug!(place, "no sound shared: the call or the sound is gone");
            return;
        };
        self.core.share_sound(call, sound);
    }
}
