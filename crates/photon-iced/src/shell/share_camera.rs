//! Sharing a second camera beside the user's own (spec 021 B46).

use photon_api::PhotonCore;

use super::Shell;
use crate::call_bar::BarMenu;

impl<C: PhotonCore> Shell<C> {
    /// Looks the cameras up as their menu opens, so it lists those plugged in now.
    pub(super) fn list_share_cameras(&self, menu: BarMenu) {
        if menu == BarMenu::Share
            && let Some(call) = &self.joined
        {
            self.core.list_devices(call);
        }
    }

    /// Shares the camera at `place` in the menu.
    pub(super) fn share_camera(&self, place: usize) {
        let cameras = self.core.call().snapshot().share_cameras.clone();
        let (Some(call), Some(camera)) = (&self.joined, cameras.get(place)) else {
            tracing::debug!(place, "no camera shared: the call or the camera is gone");
            return;
        };
        self.core.share_camera(call, camera);
    }
}
