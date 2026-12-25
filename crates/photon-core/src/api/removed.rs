//! [`RemovedApi`](photon_api) for [`Core`].

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::removed::RemovedApi;
use photon_api::removed::RemovedVm;
use photon_api::rooms::Membership;

use crate::Core;
use crate::client_port::RoomsPort;

impl<P> RemovedApi for Core<P> {
    fn removed(&self) -> &Observable<Vec<RemovedVm>> {
        self.removed.vm()
    }

    fn dismiss_removed(&self, room: &RoomId) {
        self.removed.retain(|noticed| noticed != room);
    }
}

impl<P: RoomsPort> Core<P> {
    /// Tell of the rooms the user was removed from since the last call, and close one that was
    /// open. A notice goes once the user is back in its room.
    pub(crate) fn tell_removals(&self) {
        while let Some(removed) = self.port.poll_removed() {
            let room = RoomId::new(removed.room_id.as_str());
            let Some(notice) = self.removed.heard(removed) else {
                continue;
            };
            tracing::info!(%room, "someone removed the user from the room");
            self.rooms.left(&room);
            self.calls.forget_room(&room);
            self.members.close_room(&room);
            self.moderation.close_room(&room);
            self.room_info.close_room(&room);
            self.kept_thread.close_room(&room);
            if self.kept_room.shows(&room) {
                self.kept_room.show_room(None, 0);
            }
            if self.timeline.shows(&room) {
                self.thread.close();
                self.timeline.show_room(None, 0);
            }
            self.events.notify(notice);
        }
        if self.removed.vm().snapshot().is_empty() {
            return;
        }
        let rows = self.rooms.list().snapshot();
        self.removed.retain(|room| {
            !rows
                .iter()
                .any(|row| row.id == *room && row.membership == Membership::Joined)
        });
    }
}
