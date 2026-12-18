//! The room list: one button per room, in the order the core gives.

use std::sync::Arc;

use iced::Element;
use iced::widget::{column, scrollable, text};
use photon_api::frontend::RoomListView;
use photon_api::rooms::{RoomRow, RoomsVm};

use crate::dialogs::DialogsArea;
use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// The room list as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RoomListArea {
    rows: Arc<[RoomRow]>,
    state: RoomsVm,
}

impl RoomListView for RoomListArea {
    fn show_rooms(&mut self, rows: &[RoomRow], state: &RoomsVm) {
        self.rows = rows.into();
        self.state.clone_from(state);
    }
}

impl RoomListArea {
    /// The rows last shown, in list order.
    #[must_use]
    pub fn rows(&self) -> &[RoomRow] {
        &self.rows
    }

    /// The rooms view-model last shown.
    #[must_use]
    pub const fn state(&self) -> &RoomsVm {
        &self.state
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let mut list = column![text("Rooms").size(18)].spacing(4).width(220);
        if let Some(failure) = &self.state.list_failure {
            list = list.push(text(failure.to_string()));
        } else if !self.state.loaded {
            list = list.push(text("Loading rooms…"));
        }
        for row in self.rows.iter() {
            list = list.push(
                focusable_button(text(row.name.as_ref()), Message::OpenRoom(row.id.clone()))
                    .width(iced::Fill),
            );
        }
        if self.state.loaded {
            list = list.push(DialogsArea::openers());
        }
        scrollable(list).into()
    }
}
