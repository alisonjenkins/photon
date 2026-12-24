//! The live connection readout: opened and closed from the call bar.

use photon_api::PhotonCore;

use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn open_live_stats(&self, open: bool) {
        let Some(call) = &self.joined else {
            tracing::debug!(open, "live stats ignored: no call is up");
            return;
        };
        self.core.show_live_stats(call, open);
    }
}
