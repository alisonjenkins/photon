//! Recording voice messages.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::voice_recording::VoiceRecordingMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn voice_recording(&mut self, message: VoiceRecordingMsg) -> Task<Message> {
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        // The button that was pressed goes away; the keys belong to the field again, and not to
        // the button that takes its place.
        let focus = if message == VoiceRecordingMsg::Done {
            Task::none()
        } else {
            iced::widget::operation::focus(crate::composer::FIELD_ID)
        };
        let area = &mut self.gui.voice_recording;
        let asked = match message {
            VoiceRecordingMsg::Record if area.waits_elsewhere(&draft) => {
                area.ask(Some(draft));
                None
            }
            VoiceRecordingMsg::Record | VoiceRecordingMsg::StartOver => {
                area.ask(None);
                Some(self.core.record_voice(&draft))
            }
            VoiceRecordingMsg::Keep => {
                area.ask(None);
                None
            }
            VoiceRecordingMsg::Done => {
                // What was sent may have answered a message.
                self.show_reply_of(&draft);
                None
            }
            VoiceRecordingMsg::Stop => {
                self.core.stop_recording();
                None
            }
            VoiceRecordingMsg::Send => match &self.session {
                Held::SignedIn(session) => Some(self.core.send_recording(session)),
                _ => None,
            },
            VoiceRecordingMsg::Discard => {
                self.core.discard_recording();
                None
            }
        };
        self.refresh();
        let asked = asked.map_or_else(Task::none, |asked| {
            Task::perform(asked, |()| Message::VoiceRecording(VoiceRecordingMsg::Done))
        });
        Task::batch([focus, asked])
    }
}
