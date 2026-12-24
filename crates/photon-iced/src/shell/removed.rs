//! Taking away the notice about a room the user was removed from (B99).

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn dismiss_removed(&mut self, room: &RoomId) -> Task<Message> {
        self.core.dismiss_removed(room);
        self.refresh();
        Task::none()
    }
}
