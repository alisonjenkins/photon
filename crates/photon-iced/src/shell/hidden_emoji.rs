//! Hiding a custom emoji or a sticker everywhere.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::media::MediaKey;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn hide_emoji(&mut self, picture: &MediaKey) -> Task<Message> {
        self.gui.close_actions();
        self.core.hide_emoji(picture);
        self.refresh();
        Task::none()
    }
}
