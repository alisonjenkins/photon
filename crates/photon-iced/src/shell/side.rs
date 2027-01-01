//! The side panel in the shell: closing its page, and keeping it on the open room.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::room_files::RoomFilesMsg;
use crate::room_info::RoomInfoMsg;
use crate::thread_list::ThreadListMsg;

impl<C: PhotonCore> Shell<C> {
    /// Close the side panel's page; `None` when none is open.
    pub(super) fn close_side(&mut self) -> Option<Task<Message>> {
        if self.gui.search.is_open() {
            return Some(self.close_search());
        }
        if self.gui.members_area().is_open() {
            return Some(self.members_changed(true));
        }
        if self.gui.room_info.is_open() {
            return Some(self.room_info(RoomInfoMsg::Close));
        }
        if self.gui.thread_list.is_open() {
            return Some(self.thread_list(ThreadListMsg::Close));
        }
        if self.gui.room_files.is_open() {
            return Some(self.room_files(RoomFilesMsg::Close));
        }
        None
    }

    /// Another room was opened: an open page shows that room from now on.
    pub(super) fn follow_side(&mut self) -> Task<Message> {
        if self.gui.search.is_open() {
            return self.follow_search();
        }
        if self.gui.members_area().is_open() {
            return self.open_members();
        }
        if self.gui.room_info.is_space() {
            // The space's card gives way to the room that was opened.
            return self.room_info(RoomInfoMsg::Close);
        }
        if self.gui.room_info.is_open() {
            return self.open_room_info();
        }
        if self.gui.thread_list.is_open() {
            return self.list_threads(false);
        }
        if self.gui.room_files.is_open() {
            return self.open_room_files();
        }
        Task::none()
    }
}
