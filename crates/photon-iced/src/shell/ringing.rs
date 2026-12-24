//! Calls that ring: keeping them ringing, and answering or declining them.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::ringing::CallKind;

use super::Handoff;
use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Take in what the homeserver reported about calls, and run the core's ringing while one
    /// rings.
    pub(super) fn poll_ringing(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .poll_ringing(session)
            .map_or_else(Task::none, |ringing| {
                Task::perform(ringing, |()| Message::Done)
            })
    }

    /// Open `room` and join its call, leaving the call this window is in first.
    pub(super) fn answer_call(&mut self, room: RoomId, kind: CallKind) -> Task<Message> {
        if self.joined.is_some() {
            tracing::info!(%room, "leaving the call to answer another");
            self.answering = Some((room, kind));
            return self.leave_call();
        }
        if self.idle.is_none() {
            tracing::debug!(%room, "a join or leave is running; answering after it");
            self.answering = Some((room, kind));
            return Task::none();
        }
        let opened = self.open_room(room.clone());
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%room, "answer ignored: nobody is signed in");
            return opened;
        };
        let Some(call) = self.idle.take() else {
            return opened;
        };
        tracing::info!(%room, "answering the call");
        let joined = Task::perform(self.core.join(session, call, room, kind), |result| {
            Message::CallJoined(Handoff::new(result))
        });
        self.refresh();
        Task::batch([opened, joined])
    }

    /// Call the other person of the open chat after a call that did not take place. A call
    /// this window is in ends first, as when another is answered.
    pub(super) fn call_back(&mut self, kind: CallKind) -> Task<Message> {
        if self.joined.is_none() && self.idle.is_some() {
            return self.join_call(Some(kind));
        }
        self.gui
            .open_room_id()
            .cloned()
            .map_or_else(Task::none, |room| self.answer_call(room, kind))
    }

    /// Answer the call the user picked while another was still in the way.
    pub(super) fn answer_waiting(&mut self) -> Task<Message> {
        self.answering
            .take()
            .map_or_else(Task::none, |(room, kind)| self.answer_call(room, kind))
    }

    pub(super) fn dismiss_cut_off_call(&mut self) -> Task<Message> {
        self.core.dismiss_cut_off_call();
        self.refresh();
        Task::none()
    }

    pub(super) fn decline_call(&mut self, room: &RoomId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%room, "decline ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(%room, "declining the call");
        let told = self.core.decline_call(session, room);
        self.refresh();
        Task::perform(told, |()| Message::Done)
    }
}
