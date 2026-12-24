//! [`SoundsApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::sounds::BoardSound;
use photon_api::sounds::SoundsApi;

impl<P> SoundsApi for Core<P> {
    #[tracing::instrument(name = "call.play_sound", skip(self, _call))]
    fn play_to_call(&self, _call: &Call<Joined>, sound: BoardSound) {
        self.calls.play_to_call(sound);
    }
}
