//! The open room's files page: opening it, closing it, and reading on.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::session::BoxFuture;

use super::Held;
use super::Message;
use super::Shell;
use crate::room_files::RoomFilesMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn room_files(&mut self, message: RoomFilesMsg) -> Task<Message> {
        match message {
            RoomFilesMsg::Toggle if !self.gui.room_files.is_open() => self.open_room_files(),
            RoomFilesMsg::Toggle | RoomFilesMsg::Close => {
                self.core.close_room_files();
                self.refresh();
                Task::none()
            }
            RoomFilesMsg::More => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let more = self.core.more_room_files(session);
                self.refresh();
                more.map_or_else(Task::none, read)
            }
            RoomFilesMsg::Read => {
                self.refresh();
                self.load_pictures()
            }
            RoomFilesMsg::Show(event) => {
                let Some(room) = self.gui.open_room_id().cloned() else {
                    return Task::none();
                };
                self.show_message(room, &event)
            }
            RoomFilesMsg::Uncover(key) => {
                self.core.show_picture(key);
                self.picture_covered()
            }
        }
    }

    /// Open the open room's files in place of the page there is, and read the first of them.
    pub(super) fn open_room_files(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("files page ignored: nobody is signed in");
            return Task::none();
        };
        let Some(room) = self.core.timeline().snapshot().room.clone() else {
            tracing::debug!("files page ignored: no room is open");
            return Task::none();
        };
        tracing::info!(%room, "opening the files page");
        // One page shows at a time.
        self.core.close_search();
        self.core.close_members();
        self.core.close_room_info();
        let first = self.core.open_room_files(session, &room);
        self.refresh();
        read(first)
    }
}

fn read(part: BoxFuture<()>) -> Task<Message> {
    Task::perform(part, |()| Message::RoomFiles(RoomFilesMsg::Read))
}
