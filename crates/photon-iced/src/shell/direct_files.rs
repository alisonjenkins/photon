//! Files handed straight to somebody (spec 021 B78).

use iced::Task;
use photon_api::PhotonCore;
use photon_native::files::FoundFile;

use super::Held;
use super::Message;
use super::Shell;
use crate::direct_files::DirectFileMsg;
use crate::send_files::Place;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn direct_file(&mut self, message: DirectFileMsg) -> Task<Message> {
        let work = match message {
            DirectFileMsg::Accept(id) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                self.core.accept_direct(session, &id)
            }
            DirectFileMsg::End(id) => self.core.end_direct(&id),
            DirectFileMsg::Show(file) => {
                if let Err(error) = self.core.show_saved(&file) {
                    self.file_notice = Some(error.to_string());
                }
                return Task::none();
            }
        };
        self.refresh();
        Task::perform(work, |()| Message::CoreChanged)
    }

    /// Offer `file`, which is too large for the chat, to the person the chat is with.
    pub(super) fn send_direct(&mut self, place: &Place, file: FoundFile) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let FoundFile {
            path,
            filename,
            bytes,
        } = file;
        let work = self
            .core
            .send_direct(session, &place.room, path, filename, bytes);
        self.refresh();
        Task::perform(work, |()| Message::CoreChanged)
    }
}
