//! The open room's member list: opening it, and closing it from the shell.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Show the member list as the core now has it, closing it first when `close` is set.
    pub(super) fn members_changed(&mut self, close: bool) -> Task<Message> {
        if close {
            self.core.close_members();
        }
        self.refresh();
        Task::none()
    }

    /// Open the open room's member list and run the read that fills it.
    pub(super) fn open_members(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("member list ignored: nobody is signed in");
            return Task::none();
        };
        let Some(room) = self.core.timeline().snapshot().room.clone() else {
            tracing::debug!("member list ignored: no room is open");
            return Task::none();
        };
        tracing::info!(%room, "opening member list");
        let read = self.core.open_members(session, room);
        self.refresh();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, |()| Message::MembersRead)
        })
    }
}
