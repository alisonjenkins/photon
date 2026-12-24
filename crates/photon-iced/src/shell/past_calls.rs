//! The card of past calls: reading the list, calling back and clearing it.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::past_calls::PastCallsMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn past_calls(&mut self, message: PastCallsMsg) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        match message {
            PastCallsMsg::Open => self.gui.past_calls.open(self.core.past_calls(session)),
            PastCallsMsg::Clear => {
                self.core.clear_past_calls(session);
                self.gui.past_calls.open(self.core.past_calls(session));
            }
            PastCallsMsg::Room(room) => {
                self.gui.past_calls.close();
                return self.open_room(room);
            }
            PastCallsMsg::Call(room, kind) => {
                self.gui.past_calls.close();
                return self.answer_call(room, kind);
            }
            PastCallsMsg::Close => self.gui.past_calls.close(),
        }
        Task::none()
    }
}
