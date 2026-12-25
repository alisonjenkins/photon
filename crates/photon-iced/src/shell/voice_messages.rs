//! Playing voice messages.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::voice_messages::VoiceMessageMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn voice_message(&mut self, message: VoiceMessageMsg) -> Task<Message> {
        let asked = match message {
            VoiceMessageMsg::Play { key, from } => Some(self.core.play_voice(&key, from)),
            VoiceMessageMsg::Pause => {
                self.core.pause_voice();
                None
            }
            VoiceMessageMsg::Asked => None,
            VoiceMessageMsg::Speed(speed) => {
                self.core.set_voice_speed(speed);
                None
            }
        };
        self.refresh();
        asked.map_or_else(Task::none, |asked| {
            Task::perform(asked, |()| Message::VoiceMessage(VoiceMessageMsg::Asked))
        })
    }
}
