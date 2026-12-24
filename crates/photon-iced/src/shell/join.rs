//! Joining a room by its address or a link to it.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::join::ADDRESS_FIELD;
use crate::join::JoinMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn join(&mut self, message: JoinMsg) -> Task<Message> {
        match message {
            JoinMsg::Open => {
                if !matches!(self.session, Held::SignedIn(_)) {
                    tracing::debug!("join ignored: nobody is signed in");
                    return Task::none();
                }
                self.gui.join.set_address(String::new());
                self.core.open_join();
                self.refresh();
                iced::widget::operation::focus(ADDRESS_FIELD)
            }
            JoinMsg::Address(address) => {
                self.gui.join.set_address(address);
                Task::none()
            }
            JoinMsg::LookUp => self.look_up_room(),
            JoinMsg::Link(address) => self.join_link(&address),
            JoinMsg::Reason(reason) => {
                self.gui.join.set_reason(reason);
                Task::none()
            }
            JoinMsg::Ask => self.ask_to_join(),
            JoinMsg::TakeBack => self.take_back_request(),
            JoinMsg::LookedUp | JoinMsg::Asked => {
                self.refresh();
                Task::none()
            }
            JoinMsg::Confirm => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let join = self.core.confirm_join(session);
                self.refresh();
                join.map_or_else(Task::none, |join| {
                    Task::perform(join, |room| Message::Join(JoinMsg::Joined(room)))
                })
            }
            JoinMsg::Joined(room) => {
                self.drain();
                self.refresh();
                room.map_or_else(Task::none, |room| self.open_room(room))
            }
            JoinMsg::Cancel => {
                self.core.close_join();
                self.refresh();
                Task::none()
            }
        }
    }

    /// Open the join card on the room `link` names.
    pub(super) fn join_link(&mut self, link: &str) -> Task<Message> {
        self.gui.join.set_address(link.to_owned());
        self.look_up_room()
    }

    fn look_up_room(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("room lookup ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!("looking up a room");
        let lookup = self.core.look_up_room(session, self.gui.join.address());
        self.refresh();
        lookup.map_or_else(Task::none, |lookup| {
            Task::perform(lookup, |()| Message::Join(JoinMsg::LookedUp))
        })
    }

    fn ask_to_join(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("request to join ignored: nobody is signed in");
            return Task::none();
        };
        let ask = self.core.ask_to_join(session, self.gui.join.reason());
        self.refresh();
        ask.map_or_else(Task::none, |ask| {
            Task::perform(ask, |()| Message::Join(JoinMsg::Asked))
        })
    }

    fn take_back_request(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let taken = self.core.take_back_request(session);
        self.refresh();
        taken.map_or_else(Task::none, |taken| {
            Task::perform(taken, |()| Message::Join(JoinMsg::Asked))
        })
    }
}
