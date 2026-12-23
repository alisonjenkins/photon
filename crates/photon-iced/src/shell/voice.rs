//! The call's microphone menu: picking an input profile (spec 020 T015), and push to talk.

use iced::Subscription;
use iced::Task;
use photon_api::PhotonCore;
use photon_api::voice::InputProfile;
use photon_api::voice::VoiceEdit;

use super::Message;
use super::Shell;
use crate::push_to_talk::TalkKeyMsg;

impl<C: PhotonCore> Shell<C> {
    /// Use `profile` for the microphone. It applies at once, in a call or out of one.
    pub(super) fn pick_profile(&self, profile: InputProfile) -> Task<Message> {
        if let Err(refused) = self.core.edit_voice(VoiceEdit::Profile(profile)) {
            tracing::warn!(?profile, %refused, "input profile refused");
        }
        Task::none()
    }

    /// Turn push to talk on or off, for this call and the next ones.
    pub(super) fn set_push_to_talk(&self, on: bool) -> Task<Message> {
        if let Err(refused) = self.core.edit_voice(VoiceEdit::PushToTalk(on)) {
            tracing::warn!(on, %refused, "push to talk not kept");
        }
        Task::none()
    }

    /// A key that can be the talk key went down or up. It talks only in a call; its release
    /// always counts, so a call that ends under a held key leaves nothing open.
    pub(super) fn talk_key(&self, TalkKeyMsg { key, held }: TalkKeyMsg) -> Task<Message> {
        let chosen = self.core.voice().snapshot().prefs.push_to_talk.key == key;
        if chosen && (self.joined.is_some() || !held) {
            self.core.push_to_talk(held);
        }
        Task::none()
    }

    /// Listens for the talk key while push to talk is on, and not at all otherwise.
    pub(super) fn talk_subscription(&self) -> Subscription<Message> {
        if self.core.voice().snapshot().prefs.push_to_talk.on {
            iced::event::listen_with(crate::push_to_talk::key)
        } else {
            Subscription::none()
        }
    }
}
