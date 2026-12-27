//! Pictures in messages: loading what the window shows, the picture viewer, and saving or
//! opening a message's file.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::media::SavedFile;

use super::Held;
use super::Message;
use super::Shell;
use crate::image_viewer::ViewerMsg;
use crate::image_viewer::ViewerRequest;
use crate::media::FilesMsg;
use crate::picture_menu::PictureMenuMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something on the picture viewer: pass it on, and load what it now shows.
    pub(super) fn viewer(&mut self, message: ViewerMsg) -> Task<Message> {
        let saving = match self.gui.viewer_area().update(message) {
            Some(ViewerRequest::Copy { key, name }) => {
                self.picture_menu(PictureMenuMsg::Copy { key, name })
            }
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
        self.gui.pictures().settle();
        self.gui.near_emoji.fit(&self.gui.pictures);
        self.gui.timeline.fit_pictures(&self.gui.pictures);
        let windows = [&mut self.gui.room_window, &mut self.gui.thread_window];
        for window in windows {
            window.timeline.fit_pictures(&self.gui.pictures);
        }
        let mut wanted = self.gui.wanted_pictures();
        wanted.extend(self.gui.viewer_area().wanted_still());
        let loads = self.gui.pictures().want(&*self.core, wanted);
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
                    // The core lists it with how far it is; what the last one said is old.
                    self.file_notice = None;
                    Task::perform(work, move |result| {
                        Message::Files(FilesMsg::Saved { result, open })
                    })
                }
            },
            FilesMsg::Dismiss => {
                self.file_notice = None;
                self.saved = None;
                Task::none()
            }
            FilesMsg::OpenSaved => {
                if let Some((_, file)) = self.saved.take() {
                    let line = self.open_file(&file);
                    self.say_of(line, file);
                }
                Task::none()
            }
            FilesMsg::ShowSaved => {
                if let Some((line, file)) = self.saved.take() {
                    tracing::info!("showing a saved file in its folder");
                    let line = self
                        .core
                        .show_saved(&file)
                        .map_or_else(|failed| failed.to_string(), |()| line);
                    self.say_of(line, file);
                }
                Task::none()
            }
            FilesMsg::Saved { result, open } => {
                match result {
                    Err(failed) => self.file_notice = Some(failed.to_string()),
                    Ok(file) => {
                        let line = if open && file.is_in_reach() {
                            self.open_file(&file)
                        } else {
                            file.saved_line()
                        };
                        self.say_of(line, file);
                    }
                }
                tracing::info!(line = ?self.file_notice, "file save ended");
                Task::none()
            }
        }
    }

    /// Open `file`: the line that says how it went.
    fn open_file(&self, file: &SavedFile) -> String {
        self.core
            .open_saved(file)
            .map_or_else(|failed| failed.to_string(), |()| file.opened_line())
    }

    /// Show `line`, which is about `file`, with what can be done with the file.
    fn say_of(&mut self, line: String, file: SavedFile) {
        self.file_notice = Some(line.clone());
        self.saved = file.is_in_reach().then_some((line, file));
    }
}
