//! [`KeymapApi`](photon_api) for [`Core`].

use crate::Core;
use crate::keymap;
use photon_api::Observable;
use photon_api::keymap::KeymapApi;

impl<P> KeymapApi for Core<P> {
    fn keymap(&self) -> &Observable<keymap::KeymapVm> {
        self.keymap.vm()
    }

    #[tracing::instrument(name = "keymap.rebind", skip(self))]
    fn rebind(
        &self,
        action: keymap::Action,
        chord: Option<keymap::KeyChord>,
    ) -> Result<(), keymap::Conflict> {
        self.keymap.rebind(action, chord)
    }
}
