//! Exporting a chat to a file.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::export::ExportMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn export(&mut self, message: ExportMsg) -> Task<Message> {
        let mut task = Task::none();
        match message {
            ExportMsg::Open(room) => self.core.open_export(&room),
            ExportMsg::Choose(range, format) => self.core.choose_export(range, format),
            ExportMsg::Start => {
                let Held::SignedIn(session) = &self.session else {
                    tracing::debug!("export ignored: nobody is signed in");
                    return Task::none();
                };
                if let Some(export) = self.core.start_export(session) {
                    task = Task::perform(export, |()| Message::Export(ExportMsg::Ended));
                }
            }
            ExportMsg::Ended => {}
            ExportMsg::Close => self.core.close_export(),
        }
        self.refresh();
        task
    }
}
