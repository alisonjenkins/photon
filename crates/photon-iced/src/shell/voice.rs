//! The call's microphone menu: picking an input profile (spec 020 T015).

use iced::Task;
use photon_api::PhotonCore;
use photon_api::voice::InputProfile;
use photon_api::voice::VoiceEdit;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Use `profile` for the microphone. It applies at once, in a call or out of one.
    pub(super) fn pick_profile(&self, profile: InputProfile) -> Task<Message> {
        if let Err(refused) = self.core.edit_voice(VoiceEdit::Profile(profile)) {
            tracing::warn!(?profile, %refused, "input profile refused");
        }
        Task::none()
    }
}
