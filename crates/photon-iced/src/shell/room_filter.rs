//! The room list's filter: its menu, and handing the pick to the core.

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::room_filter::BUTTON;
use crate::room_filter::FilterMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn room_filter(&mut self, message: FilterMsg) -> Task<Message> {
        self.gui.room_list.set_picking_filter(message == FilterMsg::Open);
        match message {
            FilterMsg::Open | FilterMsg::Close => return Task::none(),
            FilterMsg::Pick(filter) => self.core.filter_rooms(filter),
            FilterMsg::HideSpaces(hidden) => self.core.hide_rail(hidden),
        }
        self.refresh();
        focus(BUTTON)
    }

    /// Escape in the menu: close it, with the keyboard back on its button.
    pub(super) fn dismiss_room_filter(&mut self) -> Task<Message> {
        self.room_filter(FilterMsg::Close).chain(focus(BUTTON))
    }
}
