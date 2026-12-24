//! Reading a message aloud.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::read_aloud::ReadAloudMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn read_aloud(&mut self, message: &ReadAloudMsg) -> Task<Message> {
        match message {
            ReadAloudMsg::Start(event) => {
                self.gui.timeline_area().close_actions();
                self.core.read_message(event);
            }
            ReadAloudMsg::Stop => self.core.stop_reading(),
        }
        self.refresh();
        Task::none()
    }
}
