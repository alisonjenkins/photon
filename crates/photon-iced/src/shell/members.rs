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

    /// The Members button: open the open room's member list, or close it.
    pub(super) fn toggle_members(&mut self) -> Task<Message> {
        if self.gui.members_area().is_open() {
            return self.members_changed(true);
        }
        self.open_members()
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
        // One page shows at a time.
        self.core.close_search();
        let read = self.core.open_members(session, room);
        self.core.close_room_files();
        self.core.close_room_info();
        self.core.close_thread_list();
        self.refresh();
        let read = read.map_or_else(Task::none, |read| {
            Task::perform(read, |()| Message::MembersRead)
        });
        Task::batch([read, self.members_presence_refresh()])
    }

    /// A refresh of the list's presences ended: show it, and start the next.
    pub(super) fn members_presence_refreshed(&mut self) -> Task<Message> {
        self.refresh();
        self.members_presence_refresh()
    }

    /// Fetch the open list's presences again after a while, so they stay fresh while it is
    /// open. The core hands out one refresh at a time and none once the list closes, so at
    /// most one chain runs and it ends with the list.
    fn members_presence_refresh(&self) -> Task<Message> {
        self.core
            .members_presence_refresh()
            .map_or_else(Task::none, |refresh| {
                Task::perform(refresh, |()| Message::MembersPresenceRefreshed)
            })
    }
}
