//! Putting spaces in folders on the rail.

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;
use photon_api::space_folders::FolderChange;

use super::Message;
use super::Shell;
use crate::space_folders::NAME_FIELD;
use crate::space_folders::SpaceFoldersMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn space_folders(&mut self, message: SpaceFoldersMsg) -> Task<Message> {
        match message {
            SpaceFoldersMsg::Open => self.gui.space_folders.set_open(true),
            SpaceFoldersMsg::Close => self.gui.space_folders.set_open(false),
            SpaceFoldersMsg::Pick(folder) => self.gui.space_folders.pick(Some(folder)),
            SpaceFoldersMsg::Add => {
                self.core.change_space_folders(FolderChange::Add);
                let folders = self.core.space_folders().snapshot();
                let added = folders.last().map(|folder| folder.id);
                self.gui.space_folders.pick(added);
                self.refresh();
                return focus(NAME_FIELD);
            }
            SpaceFoldersMsg::Change(change) => {
                self.core.change_space_folders(change);
                self.refresh();
            }
        }
        Task::none()
    }
}
