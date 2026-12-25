//! Reading a text file in the chat.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::media::FilesMsg;
use crate::text_file::TextFileMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn text_file(&mut self, message: TextFileMsg) -> Task<Message> {
        match message {
            TextFileMsg::Open { key, name } => {
                self.gui.timeline_area().close_actions();
                let reading = self.core.open_text_file(&key, &name);
                self.refresh();
                return Task::perform(reading, |()| Message::TextFile(TextFileMsg::Read));
            }
            TextFileMsg::Read => self.refresh(),
            TextFileMsg::Copy(text) => {
                return iced::clipboard::write(text.to_string()).discard();
            }
            TextFileMsg::Save => {
                let file = self.gui.text_file.file();
                self.core.close_text_file();
                self.refresh();
                if let Some((key, name)) = file {
                    return self.files(FilesMsg::Save {
                        key,
                        name,
                        open: false,
                    });
                }
            }
            TextFileMsg::Close => {
                self.core.close_text_file();
                self.refresh();
            }
        }
        Task::none()
    }
}
