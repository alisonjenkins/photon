//! Putting spaces in folders on the rail.

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;
use photon_api::room_menu::RoomMove;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::RailPart;

use super::Held;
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
            SpaceFoldersMsg::Move(part, step) => return self.move_on_rail(&part, step),
            SpaceFoldersMsg::Moved(result) => {
                self.gui.space_folders.show_failure(result.err());
                self.drain();
                self.refresh();
            }
        }
        Task::none()
    }

    /// The core ignores a second move while one is going.
    fn move_on_rail(&self, part: &RailPart, step: RoomMove) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("moving a space ignored: nobody is signed in");
            return Task::none();
        };
        let Some(going) = self.core.move_on_rail(session, part, step) else {
            return Task::none();
        };
        Task::perform(going, |result| {
            Message::SpaceFolders(SpaceFoldersMsg::Moved(result))
        })
    }
}
