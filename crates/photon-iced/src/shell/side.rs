//! The side panel in the shell: closing its page, and keeping it on the open room.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Close the side panel's page, if one is open.
    pub(super) fn close_side(&mut self) -> Task<Message> {
        if self.gui.members_area().is_open() {
            return self.members_changed(true);
        }
        Task::none()
    }

    /// Another room was opened: an open page shows that room from now on.
    pub(super) fn follow_side(&mut self) -> Task<Message> {
        if self.gui.members_area().is_open() {
            return self.open_members();
        }
        Task::none()
    }
}
