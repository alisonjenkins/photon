//! The rooms of the space whose settings are open.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::session::BoxFuture;

use super::Held;
use super::Message;
use super::Shell;
use crate::space_rooms::ADD_FIELD;
use crate::space_rooms::SpaceRoomsMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn space_rooms(&mut self, message: SpaceRoomsMsg) -> Task<Message> {
        match message {
            SpaceRoomsMsg::Ended => {
                self.refresh();
                Task::none()
            }
            SpaceRoomsMsg::Add if self.gui.space_rooms.query().is_some() => {
                self.gui.space_rooms.set_query(None);
                Task::none()
            }
            SpaceRoomsMsg::Add => {
                self.gui.space_rooms.set_query(Some(String::new()));
                self.find_rooms_to_add();
                iced::widget::operation::focus(ADD_FIELD)
            }
            SpaceRoomsMsg::Query(query) => {
                self.gui.space_rooms.set_query(Some(query));
                self.find_rooms_to_add();
                Task::none()
            }
            SpaceRoomsMsg::Change(change) => {
                let Held::SignedIn(session) = &self.session else {
                    tracing::debug!("space change ignored: nobody is signed in");
                    return Task::none();
                };
                let change = self.core.change_space(session, change);
                self.run_space_rooms(change)
            }
        }
    }

    /// Read the rooms of `space`, whose settings opened.
    pub(super) fn open_space_rooms(&mut self, space: RoomId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let read = self.core.open_space_rooms(session, space);
        self.run_space_rooms(read)
    }

    /// Show the rooms there are to add, while they are searched.
    pub(super) fn find_rooms_to_add(&mut self) {
        if let Some(query) = self.gui.space_rooms.query() {
            let found = self.core.rooms_to_add(query);
            self.gui.space_rooms.show_found(found);
        }
    }

    fn run_space_rooms(&mut self, request: Option<BoxFuture<()>>) -> Task<Message> {
        self.refresh();
        request.map_or_else(Task::none, |request| {
            Task::perform(request, |()| Message::SpaceRooms(SpaceRoomsMsg::Ended))
        })
    }
}
