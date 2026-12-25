//! Links to a call: copying one, and opening one.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::rooms::RoomRow;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Ask the core for a link to the call this device is in, to put on the clipboard.
    pub(super) fn copy_call_link(&self) -> Task<Message> {
        let call = self.core.call().snapshot();
        call.room.as_ref().map_or_else(Task::none, |room| {
            tracing::info!("copying a link to the call");
            Task::perform(self.core.copy_call_link(room), Message::PermalinkMade)
        })
    }

    /// Open `room`, and the check before joining if a call goes on there. Whoever has that check
    /// switched off presses Join in the room: a link alone never puts anybody in a call.
    pub(super) fn open_call_link(&mut self, room: &RoomId) -> Task<Message> {
        let rooms = self.core.room_list().snapshot();
        let goes_on = rooms
            .iter()
            .find(|row| row.id == *room && row.in_call())
            .map(RoomRow::joins_as);
        let opened = self.open_room(room.clone());
        if let Some(kind) = goes_on.filter(|_| self.idle.is_some())
            && self.core.open_device_check(room, kind)
        {
            tracing::info!(%room, "a link leads to a call; checking the devices");
            self.gui.device_check.rings(None);
            self.refresh();
        }
        opened
    }
}
