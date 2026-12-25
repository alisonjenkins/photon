//! [`CloseRoomApi`](photon_api) for [`Core`].

use photon_api::RoomId;
use photon_api::close_room::CloseRoomApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;

use crate::Core;

impl<P> CloseRoomApi for Core<P> {
    fn close_room(&self, _: &Session<SignedIn>) -> Option<RoomId> {
        self.close_open_room()
    }
}

impl<P> Core<P> {
    /// Show no room in place of the open one, and say which that was.
    pub(crate) fn close_open_room(&self) -> Option<RoomId> {
        let room = self.rooms.close_open()?;
        tracing::info!(%room, "closing the open room");
        self.calls.forget_room(&room);
        self.members.close_room(&room);
        self.moderation.close_room(&room);
        self.pins.close();
        self.room_info.close_room(&room);
        self.thread.close();
        self.timeline.show_room(None, 0);
        Some(room)
    }
}
