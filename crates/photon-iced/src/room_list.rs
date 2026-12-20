//! The room list: one button per room, in the order the core gives.

use iced::Widget as _;
use std::sync::Arc;

use iced::Element;
use iced::widget::{column, scrollable, text};
use photon_api::capabilities::{CanEditRoom, CanModerate};
use photon_api::frontend::RoomListView;
use photon_api::ids::RoomId;
use photon_api::parts::RoomRowParts;
use photon_api::rooms::{CallPerson, Membership, RoomKind, RoomRow, RoomsVm, UnreadBadge};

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

    /// The row of `room`, if the list has it.
    #[must_use]
    pub fn row(&self, room: &RoomId) -> Option<&RoomRow> {
        self.rows.iter().find(|row| row.id == *room)
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let mut list = column![text("Rooms").size(18)].spacing(4).width(iced::Fill);
        if let Some(failure) = &self.state.list_failure {
            list = list.push(text(failure.to_string()).boxed());
        } else if !self.state.loaded {
            list = list.push(text("Loading rooms…").boxed());
        }
        for row in self.rows.iter() {
            let mut label = RowLabel::default();
            row.draw(&mut label);
            list = list.push(
                focusable_button(text(label.0), Message::OpenRoom(row.id.clone()))
                    .width(iced::Fill)
                    .boxed(),
            );
        }
        if self.state.loaded {
            list = list.push(DialogsArea::openers());
        }
        scrollable(list).boxed()
    }
}

/// One row's pieces as the words on its button.
#[derive(Default)]
struct RowLabel(String);

impl RoomRowParts for RowLabel {
    fn room(&mut self, _id: &RoomId, _kind: &RoomKind, _membership: Membership) {}

    fn name(&mut self, name: &str) {
        name.clone_into(&mut self.0);
    }

    // Pictures, badges and who is in a call come with the room list drawing task.
    fn avatar(&mut self, _uri: &str) {}

    fn unread(&mut self, _badge: UnreadBadge, _mentions: u32) {}

    fn call(&mut self, _people: &[CallPerson]) {}

    // Nothing in iced acts on a room's powers from its row yet.
    fn capabilities(&mut self, _moderate: Option<&CanModerate>, _edit_room: Option<&CanEditRoom>) {}
}

#[cfg(test)]
mod tests {
    use iced_test::simulator;

    use super::*;

    #[test]
    fn a_room_shows_its_name() {
        let mut area = RoomListArea::default();
        area.show_rooms(
            &[RoomRow {
                unread: UnreadBadge::Count(3),
                ..RoomRow::new(RoomId::new("!a:example.org"), "General")
            }],
            &RoomsVm::default(),
        );
        assert!(simulator(area.view()).find("General").is_ok());
    }
}
