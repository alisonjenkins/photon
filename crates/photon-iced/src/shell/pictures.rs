//! Pictures in messages: loading what the window shows, the picture viewer, and saving or
//! opening a message's file.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::image_viewer::ViewerMsg;
use crate::image_viewer::ViewerRequest;
use crate::media::FilesMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something on the picture viewer: pass it on, and load what it now shows.
    pub(super) fn viewer(&mut self, message: ViewerMsg) -> Task<Message> {
        let saving = match self.gui.viewer_area().update(message) {
            Some(ViewerRequest::Save { key, name }) => self.files(FilesMsg::Save {
                key,
                name,
                open: false,
            }),
            None => Task::none(),
        };
        Task::batch([saving, self.load_pictures()])
    }

    /// Ask the core for each picture the window now shows, and drop the rest. Each load
    /// publishes the picture, which wakes the shell to draw it.
    pub(super) fn load_pictures(&mut self) -> Task<Message> {
        let wanted = self.gui.wanted_pictures();
        let loads = self.gui.pictures().want(&*self.core, wanted);
        self.gui.pictures().settle();
        Task::batch(loads.into_iter().map(|load| Task::future(load).discard()))
    }

    /// Look up the links shown that have no preview yet. What is found is published, which
    /// wakes the shell to draw it and to ask for more.
    pub(super) fn load_link_previews(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .load_link_previews(session)
            .map_or_else(Task::none, |load| Task::future(load).discard())
    }

    /// Save a message's file, and say how it went.
    pub(super) fn files(&mut self, message: FilesMsg) -> Task<Message> {
        match message {
            FilesMsg::Save { key, name, open } => match self.core.save_file(&key, &name) {
                Err(failed) => {
                    tracing::warn!(error = %failed, "file not saved");
                    self.file_notice = Some(failed.to_string());
                    Task::none()
                }
                Ok(work) => {
                    tracing::info!(open, "saving a file");
                    self.file_notice = Some(self.core.saving_line(&name));
                    Task::perform(work, move |result| {
                        Message::Files(FilesMsg::Saved { result, open })
                    })
                }
            },
            FilesMsg::Saved { result, open } => {
                let line = match result {
                    Err(failed) => failed.to_string(),
                    Ok(file) if !open => file.saved_line(),
                    Ok(file) => self
                        .core
                        .open_saved(&file)
                        .map_or_else(|failed| failed.to_string(), |()| file.opened_line()),
                };
                tracing::info!(%line, "file save ended");
                self.file_notice = Some(line);
                Task::none()
            }
        }
    }
}
