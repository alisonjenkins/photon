//! Writing what the call is about.

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::call_topic::CallTopicMsg;
use crate::call_topic::TOPIC_FIELD;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn call_topic(&mut self, message: CallTopicMsg) -> Task<Message> {
        let opens = message == CallTopicMsg::Edit;
        if let Some(topic) = self.gui.call_area().write_topic(message)
            && let Some(call) = &self.joined
        {
            self.core.set_call_topic(call, &topic);
        }
        if opens {
            return focus(TOPIC_FIELD);
        }
        Task::none()
    }
}
