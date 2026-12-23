//! Seeing a message's source.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::source::SourceMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn source(&mut self, message: SourceMsg) -> Task<Message> {
        match message {
            SourceMsg::Open(event) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                self.gui.timeline_area().close_actions();
                let reading = self.core.open_source(session, &event);
                self.refresh();
                if let Some(reading) = reading {
                    return Task::perform(reading, |()| Message::Source(SourceMsg::Read));
                }
            }
            SourceMsg::Read => {
                self.drain();
                self.refresh();
            }
            SourceMsg::Copy(json) => return iced::clipboard::write(json.to_string()).discard(),
            SourceMsg::Close => {
                self.core.close_source();
                self.refresh();
            }
        }
        Task::none()
    }
}
