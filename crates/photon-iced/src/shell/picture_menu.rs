//! The menu of a picture in a message, and copying a picture to the clipboard.

use std::sync::Arc;

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;

use super::Message;
use super::Shell;
use crate::media::FilesMsg;
use crate::picture_menu;
use crate::picture_menu::PictureCopies;
use crate::picture_menu::PictureMenuMsg;
use crate::picture_menu::Step;

impl<C: PhotonCore> Shell<C> {
    /// Copy pictures through `copies`.
    #[must_use]
    pub fn with_picture_copies(mut self, copies: PictureCopies) -> Self {
        self.picture_copies = copies;
        self
    }

    /// Open or close the menu, or copy a picture.
    pub(super) fn picture_menu(&mut self, message: PictureMenuMsg) -> Task<Message> {
        match message {
            PictureMenuMsg::Close => self.gui.timeline_area().picture_menu = None,
            PictureMenuMsg::Copied(result) => {
                if let Err(why) = &result {
                    tracing::warn!(%why, "picture not copied");
                }
                if let Some(line) = self.picture_copies.ended(result) {
                    self.file_notice = Some(line);
                }
            }
            PictureMenuMsg::Copy { key, name } => {
                self.gui.timeline_area().picture_menu = None;
                return self.copy_picture(&key, name);
            }
            PictureMenuMsg::Fetched => return self.go_on_copying(),
            PictureMenuMsg::Open(row) => self.gui.timeline_area().picture_menu = Some(row),
            PictureMenuMsg::OpenByKey(row) => {
                self.gui.timeline_area().picture_menu = Some(row);
                return focus(picture_menu::FIRST_LINE);
            }
        }
        Task::none()
    }

    /// Fetch the whole picture `key`, called `name`, for the clipboard.
    fn copy_picture(&mut self, key: &MediaKey, name: Arc<str>) -> Task<Message> {
        tracing::info!("copying a picture");
        self.file_notice = Some(picture_menu::copying_line(&name));
        let request = self.core.picture(key, PictureSize::Full);
        self.picture_copies.start(name, request.state);
        // With no load of its own, another request has it, whose end wakes the shell.
        request.load.map_or_else(
            || self.go_on_copying(),
            |load| Task::perform(load, |()| Message::PictureMenu(PictureMenuMsg::Fetched)),
        )
    }

    /// Hand a picture that has arrived to the clipboard.
    pub(super) fn go_on_copying(&mut self) -> Task<Message> {
        match self.picture_copies.step() {
            Step::Wait => Task::none(),
            Step::Write(write) => Task::perform(write, |result| {
                Message::PictureMenu(PictureMenuMsg::Copied(result))
            }),
            Step::Failed(line) => {
                tracing::warn!("the picture to copy could not be fetched");
                self.file_notice = Some(line);
                Task::none()
            }
        }
    }

    /// A save asked for in the menu closes it.
    pub(super) fn save_from_menu(&mut self, message: FilesMsg) -> Task<Message> {
        if matches!(message, FilesMsg::Save { .. }) {
            self.gui.timeline_area().picture_menu = None;
        }
        self.files(message)
    }
}
