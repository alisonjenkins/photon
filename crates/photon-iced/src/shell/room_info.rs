//! The open room's panel: opening it, closing it, and following the room while it is open.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::room_info::RoomInfoMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn room_info(&mut self, message: RoomInfoMsg) -> Task<Message> {
        match message {
            RoomInfoMsg::Toggle if !self.gui.room_info.is_open() => self.open_room_info(),
            RoomInfoMsg::Toggle | RoomInfoMsg::Close => {
                self.core.close_room_info();
                self.refresh();
                Task::none()
            }
            RoomInfoMsg::Read(goes_on) => {
                self.refresh();
                if goes_on {
                    self.follow_room_info()
                } else {
                    Task::none()
                }
            }
        }
    }

    /// Open the open room's panel in place of the member list, and run the read that fills it.
    pub(super) fn open_room_info(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("room panel ignored: nobody is signed in");
            return Task::none();
        };
        let Some(room) = self.core.timeline().snapshot().room.clone() else {
            tracing::debug!("room panel ignored: no room is open");
            return Task::none();
        };
        let read = self.core.open_room_info(session, room);
        self.core.close_members();
        self.refresh();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, |goes_on| {
                Message::RoomInfo(RoomInfoMsg::Read(goes_on))
            })
        })
    }

    /// Wait for the room's next change. The core hands out one wait at a time and ends it once
    /// the panel closes, so at most one chain runs.
    fn follow_room_info(&self) -> Task<Message> {
        self.core
            .follow_room_info()
            .map_or_else(Task::none, |next| {
                Task::perform(next, |goes_on| {
                    Message::RoomInfo(RoomInfoMsg::Read(goes_on))
                })
            })
    }
}
