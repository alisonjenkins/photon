//! [`VoiceApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::Observable;
use photon_api::voice::VoiceApi;
use photon_api::voice::VoiceEdit;
use photon_api::voice::VoiceEditError;
use photon_api::voice::VoiceVm;

impl<P> VoiceApi for Core<P> {
    fn voice(&self) -> &Observable<VoiceVm> {
        self.voice_page.vm()
    }

    #[tracing::instrument(name = "voice.edit", skip(self))]
    fn edit_voice(&self, edit: VoiceEdit) -> Result<(), VoiceEditError> {
        self.voice_page.edit_voice(edit)
    }

    fn push_to_talk(&self, held: bool) {
        self.voice_page.push_to_talk(held);
    }

    fn set_mic_test(&self, on: bool) {
        self.voice_page.set_mic_test(on);
    }
}
