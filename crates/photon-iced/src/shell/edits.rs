//! Seeing how a message was edited.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::edits::EditsMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn edits(&mut self, message: EditsMsg) -> Task<Message> {
        match message {
            EditsMsg::Open(event) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let reading = self.core.open_edits(session, &event);
                self.refresh();
                if let Some(reading) = reading {
                    return Task::perform(reading, |()| Message::Edits(EditsMsg::Read));
                }
            }
            EditsMsg::Read => {
                self.drain();
                self.refresh();
            }
            EditsMsg::Close => {
                self.core.close_edits();
                self.refresh();
            }
        }
        Task::none()
    }
}
