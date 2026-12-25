//! The addresses of the room whose panel is open: reading them and changing them.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::addresses::AddressEdit;

use super::Held;
use super::Message;
use super::Shell;
use crate::addresses::AddressesMsg;
use crate::room_info::RoomInfoMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn addresses(&mut self, message: AddressesMsg) -> Task<Message> {
        match message {
            AddressesMsg::Toggle => {
                if self.gui.room_info.addresses_mut().toggle() {
                    self.load_addresses()
                } else {
                    Task::none()
                }
            }
            AddressesMsg::Type(typed) => {
                self.gui.room_info.addresses_mut().type_new(typed);
                Task::none()
            }
            AddressesMsg::Add => {
                let edit = self.gui.room_info.addresses_mut().new_address();
                edit.map_or_else(Task::none, |edit| {
                    self.change_addresses(edit, AddressesMsg::Added)
                })
            }
            AddressesMsg::Change(edit) => self.change_addresses(edit, |_| AddressesMsg::Read),
            AddressesMsg::Added(added) => {
                if added {
                    self.gui.room_info.addresses_mut().type_new(String::new());
                }
                self.refresh();
                Task::none()
            }
            AddressesMsg::Read => {
                self.refresh();
                Task::none()
            }
        }
    }

    fn load_addresses(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("addresses not read: nobody is signed in");
            return Task::none();
        };
        let read = self.core.load_addresses(session);
        self.refresh();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, |()| {
                Message::RoomInfo(RoomInfoMsg::Addresses(AddressesMsg::Read))
            })
        })
    }

    fn change_addresses(
        &mut self,
        edit: AddressEdit,
        ended: impl Fn(bool) -> AddressesMsg + Send + 'static,
    ) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("address change ignored: nobody is signed in");
            return Task::none();
        };
        let change = self.core.change_addresses(session, edit);
        self.refresh();
        change.map_or_else(Task::none, |change| {
            Task::perform(change, move |made| {
                Message::RoomInfo(RoomInfoMsg::Addresses(ended(made)))
            })
        })
    }
}
