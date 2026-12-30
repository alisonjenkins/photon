//! Answering which screen or window to share.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::share_picker::SharePickerMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn share_picker(&mut self, message: SharePickerMsg) -> Task<Message> {
        if let Some(question) = self.gui.share_picker.asked() {
            match message {
                SharePickerMsg::Choose(choice) => self.core.choose_share(question, &choice),
                SharePickerMsg::Cancel => self.core.cancel_share_question(question),
            }
            self.refresh();
        }
        Task::none()
    }
}
