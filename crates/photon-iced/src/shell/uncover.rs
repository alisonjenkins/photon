//! Showing a message that is hidden for a word in it.

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn uncover(&mut self, event: &EventId) -> Task<Message> {
        self.core.uncover(event);
        self.refresh();
        Task::none()
    }
}
