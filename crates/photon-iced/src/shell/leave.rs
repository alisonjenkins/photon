//! Leaving a room: asking first, leaving its call before the room, and clearing the screen.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::rooms::RoomsFailure;

use super::Held;
use super::Message;
use super::Shell;
use crate::leave::LeaveMsg;

impl<C: PhotonCore> Shell<C> {
    /// Open, close, confirm or finish the leave card.
    pub(super) fn leave(&mut self, message: LeaveMsg) -> Task<Message> {
        let task = match message {
            LeaveMsg::Ask(room) => self.ask_leave(room),
            LeaveMsg::Checked | LeaveMsg::HandedOver => Task::none(),
            LeaveMsg::Confirm => self.confirm_leave(),
            LeaveMsg::HandOver(user) => self.hand_over(&user),
            LeaveMsg::Keep => {
                self.core.keep_room();
                Task::none()
            }
            LeaveMsg::Left(result) => self.room_left(&result),
            LeaveMsg::PickHeir(user) => {
                self.gui.leave.pick(user);
                Task::none()
            }
        };
        self.refresh();
        task
    }

    fn ask_leave(&self, room: RoomId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%room, "leave ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(%room, "asking before leaving the room");
        // It may have been asked for there.
        self.core.close_room_menu();
        self.core
            .ask_leave(session, room)
            .map_or_else(Task::none, |check| {
                Task::perform(check, |()| Message::Leave(LeaveMsg::Checked))
            })
    }

    fn hand_over(&self, user: &UserId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("hand over ignored: nobody is signed in");
            return Task::none();
        };
        self.core
            .hand_over(session, user)
            .map_or_else(Task::none, |asked| {
                Task::perform(asked, |()| Message::Leave(LeaveMsg::HandedOver))
            })
    }

    fn confirm_leave(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("leave ignored: nobody is signed in");
            return Task::none();
        };
        let Some(leave) = self.core.confirm_leave(session) else {
            return Task::none();
        };
        let leave = Task::perform(leave, |result| Message::Leave(LeaveMsg::Left(result)));
        // Out of the call first, while this account may still say so in the room.
        let card = self.core.leaving().snapshot();
        let room = card.as_ref().as_ref().map(|card| &card.room);
        if self.joined.as_ref().map(photon_api::calls::Call::room) == room {
            return self.leave_call().chain(leave);
        }
        leave
    }

    /// The room is gone: nothing is on screen until the user picks another.
    fn room_left(&mut self, result: &Result<RoomId, RoomsFailure>) -> Task<Message> {
        match result {
            Ok(room) => {
                tracing::info!(%room, "left the room");
                if self.gui.open_room.as_ref() == Some(room) {
                    self.gui.open_room = None;
                    self.gui.composer.close();
                }
            }
            Err(failure) => tracing::warn!(%failure, "room not left"),
        }
        self.drain();
        Task::none()
    }
}
